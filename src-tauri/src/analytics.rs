use super::{
    empty_token_usage, merge_token_usage, TokenUsage, TokenUsageSample, UsageSnapshot, UsageWindow,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap},
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::Path,
};

#[derive(Default)]
pub(super) struct History {
    observations: HashMap<String, Vec<Observation>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Observation {
    at: DateTime<Utc>,
    windows: Vec<UsageWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CycleComparison {
    window_id: String,
    label: String,
    current: CycleSummary,
    previous: Option<CycleSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CycleSummary {
    #[serde(default)]
    priced_sample_count: usize,
    #[serde(default)]
    priced_cost_low_usd: Option<f64>,
    #[serde(default)]
    priced_cost_high_usd: Option<f64>,
    cache_write_tokens: f64,
    start_at: String,
    end_at: String,
    token_usage: TokenUsage,
    cost_low_usd: Option<f64>,
    cost_high_usd: Option<f64>,
    models: Vec<String>,
    unknown_price_models: Vec<String>,
    sample_count: usize,
    observed_from: Option<String>,
    observed_until: Option<String>,
    observed_percent: f64,
    tokens_per_percent: Option<f64>,
    cost_per_percent_low: Option<f64>,
    cost_per_percent_high: Option<f64>,
    quota_drops: usize,
}

pub(super) fn record_snapshot(
    root: &Path,
    history: &mut History,
    snapshot: &UsageSnapshot,
) -> Result<(), String> {
    let provider = snapshot.provider.label().to_lowercase();
    let path = root.join(format!("quota-history-{provider}.jsonl"));
    let observations = load_observations(history, &provider, &path)?;
    let at = DateTime::parse_from_rfc3339(&snapshot.updated_at)
        .map_err(|error| error.to_string())?
        .with_timezone(&Utc);
    if observations.last().is_none_or(|previous| previous.at < at) {
        let observation = Observation {
            at,
            windows: snapshot.windows.clone(),
            plan_name: Some(snapshot.plan_name.clone()),
        };
        let serialized = serde_json::to_string(&observation).map_err(|error| error.to_string())?;
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .map_err(|error| error.to_string())?;
        writeln!(file, "{serialized}").map_err(|error| format!("记录额度历史失败: {error}"))?;
        observations.push(observation);
    }
    Ok(())
}

fn load_observations<'a>(
    history: &'a mut History,
    provider: &str,
    path: &Path,
) -> Result<&'a mut Vec<Observation>, String> {
    use std::collections::hash_map::Entry;
    match history.observations.entry(provider.to_owned()) {
        Entry::Occupied(entry) => Ok(entry.into_mut()),
        Entry::Vacant(entry) => {
            let observations = match fs::File::open(path) {
                Ok(file) => BufReader::new(file)
                    .lines()
                    .map(|line| {
                        serde_json::from_str(&line.map_err(|error| error.to_string())?)
                            .map_err(|error| format!("用量历史无法解析: {error}"))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(error) => return Err(error.to_string()),
            };
            Ok(entry.insert(observations))
        }
    }
}

// Refreshes need timestamps and quota windows, not owned copies of history or plan names.
struct QuotaPoint<'a> {
    at: DateTime<Utc>,
    windows: &'a [UsageWindow],
}

impl<'a> From<&'a Observation> for QuotaPoint<'a> {
    fn from(observation: &'a Observation) -> Self {
        Self { at: observation.at, windows: &observation.windows }
    }
}

pub(super) fn enrich(
    root: &Path,
    history: &mut History,
    snapshot: &mut UsageSnapshot,
    samples: &[TokenUsageSample],
) -> Result<(), String> {
    record_snapshot(root, history, snapshot)?;
    let provider = snapshot.provider.label().to_lowercase();
    let observations = history.observations.get(&provider).expect("history initialized");
    let mut points: Vec<_> = observations.iter().map(QuotaPoint::from).collect();
    let mut timed_samples = Vec::with_capacity(samples.len());
    for sample in samples {
        let at = DateTime::parse_from_rfc3339(&sample.timestamp)
            .map_err(|error| error.to_string())?
            .with_timezone(&Utc);
        timed_samples.push((at, sample));
        if !sample.windows.is_empty() {
            points.push(QuotaPoint { at, windows: &sample.windows });
        }
    }
    // Stable sorting keeps historical readings first when sample timestamps tie.
    points.sort_by_key(|point| point.at);
    timed_samples.sort_by_key(|(at, _)| *at);
    snapshot.cycle_comparisons = snapshot
        .windows
        .iter()
        .filter_map(|window| {
            let end = DateTime::parse_from_rfc3339(&window.reset_at)
                .ok()?
                .with_timezone(&Utc);
            if window.window_duration_mins == 0 {
                return None;
            }
            let duration = Duration::minutes(window.window_duration_mins as i64);
            let previous_end = points
                .iter()
                .flat_map(|point| point.windows.iter())
                .filter(|candidate| candidate.window_duration_mins == window.window_duration_mins)
                .filter_map(|candidate| {
                    DateTime::parse_from_rfc3339(&candidate.reset_at)
                        .ok()
                        .map(|time| time.with_timezone(&Utc))
                })
                // Reset estimates can drift by minutes or days. Never compare overlapping usage.
                .filter(|time| *time <= end - duration)
                .max();
            Some(CycleComparison {
                window_id: window.id.clone(),
                label: window.label.clone(),
                current: summarize(
                    end - duration,
                    end,
                    window.window_duration_mins,
                    &points,
                    &timed_samples,
                    &provider,
                ),
                previous: previous_end.map(|end| {
                    summarize(
                        end - duration,
                        end,
                        window.window_duration_mins,
                        &points,
                        &timed_samples,
                        &provider,
                    )
                }),
            })
        })
        .collect();
    Ok(())
}

fn same_cycle_end(left: DateTime<Utc>, right: DateTime<Utc>, provider: &str) -> bool {
    // Claude 账号接口的同一重置秒存在小数秒漂移；仅归并统计，不改原始时间。
    // Codex can report slightly different reset times for the same window.
    match provider {
        "codex" => (left - right).abs() <= Duration::seconds(60),
        "claude" => left.timestamp() == right.timestamp(),
        _ => left == right,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProviderComparison {
    days: Vec<DayUsage>,
    updated_at: Option<String>,
    antigravity_error: Option<String>,
}

#[derive(Serialize)]
struct DayUsage {
    date: String,
    codex: Option<f64>,
    antigravity: Option<u64>,
    dsh: Option<f64>,
}

fn dsh_days(raw: &[u8]) -> Result<HashMap<String, f64>, String> {
    let invalid = "DSH 用量缓存格式异常，请更新 DSH 统计后重试";
    let cache: serde_json::Value = serde_json::from_slice(raw).map_err(|_| invalid)?;
    if cache["version"] != 4 {
        return Err("暂仅支持 DSH v4 用量缓存".into());
    }
    let mut days = HashMap::new();
    for session in cache["sessions"].as_object().ok_or(invalid)?.values() {
        for (day, entry) in session["days"].as_object().ok_or(invalid)? {
            chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| invalid)?;
            for field in ["inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens"] {
                *days.entry(day.clone()).or_insert(0.0) +=
                    entry["totals"][field].as_u64().ok_or(invalid)? as f64;
            }
        }
    }
    Ok(days)
}

fn read_dsh() -> Result<(HashMap<String, f64>, String), String> {
    let path = dirs::home_dir().ok_or("无法定位用户目录")?.join(".dsh/storages/usage-cache.json");
    let file = fs::File::open(path).map_err(|_| "未找到可读的 DSH 统计，请先在 DSH 中打开用量页")?;
    let updated = file.metadata().and_then(|m| m.modified()).map_err(|_| "无法读取 DSH 更新时间")?;
    let raw = std::io::read_to_string(file).map_err(|_| "读取 DSH 统计失败")?;
    Ok((dsh_days(raw.as_bytes())?, DateTime::<Utc>::from(updated).to_rfc3339()))
}

pub(super) fn compare_providers(samples: &[TokenUsageSample], app: &tauri::AppHandle, settings: super::StoredSettings) -> Result<ProviderComparison, String> {
    let dsh_data = settings.dsh_monitoring_enabled.then(read_dsh).and_then(Result::ok);
    let updated_at = dsh_data.as_ref().map(|(_, updated)| updated.clone());
    let today = chrono::Local::now().date_naive();
    let (ag, antigravity_error) = if settings.antigravity_monitoring_enabled {
        super::antigravity::cached_days(app, today)
    } else { (Default::default(), None) };
    let mut days: Vec<_> = (0..7).map(|offset| {
        let date = (today - Duration::days(offset)).to_string();
        DayUsage {
            antigravity: ag.get(&date).copied(),
            dsh: dsh_data.as_ref().and_then(|(map, _)| map.get(&date).copied()),
            date, codex: None,
        }
    }).collect();
    for sample in samples {
        let Some(total) = sample.token_usage.total else { continue };
        let at = DateTime::parse_from_rfc3339(&sample.timestamp).map_err(|_| "Codex 记录时间无效")?;
        let offset = (today - at.with_timezone(&chrono::Local).date_naive()).num_days();
        if let Some(day) = days.get_mut(offset as usize) {
            *day.codex.get_or_insert(0.0) += total;
        }
    }
    Ok(ProviderComparison { days, updated_at, antigravity_error })
}
fn summarize(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    duration: u64,
    points: &[QuotaPoint<'_>],
    samples: &[(DateTime<Utc>, &TokenUsageSample)],
    provider: &str,
) -> CycleSummary {
    // enrich sorts samples once. Borrow the half-open window without copying it.
    let first = samples.partition_point(|(at, _)| *at < start);
    let stop = samples.partition_point(|(at, _)| *at < end);
    let cycle_samples = &samples[first..stop];
    let mut usage = empty_token_usage();
    let mut low = 0.0;
    let mut high = 0.0;
    let mut priced_sample_count = 0;
    let mut models = BTreeSet::new();
    let mut unknown = BTreeSet::new();
    for &(_, sample) in cycle_samples {
        merge_token_usage(&mut usage, &sample.token_usage);
        models.insert(sample.model.clone());
        if let Some((min, max)) = cost(sample, provider) {
            priced_sample_count += 1;
            low += min;
            high += max;
        } else {
            unknown.insert(sample.model.clone());
        }
    }
    // Points and samples share the same half-open cycle bounds.
    let from = points.partition_point(|point| point.at < start);
    let until = points.partition_point(|point| point.at < end);
    let readings = points[from..until]
        .iter()
        .filter_map(|point| {
            let window = point.windows.iter().find(|window| {
                window.window_duration_mins == duration
                    && DateTime::parse_from_rfc3339(&window.reset_at)
                        .is_ok_and(|reset| same_cycle_end(reset.with_timezone(&Utc), end, provider))
            })?;
            if window.total <= 0.0 {
                return None;
            }
            let percent = window.used * 100.0 / window.total;
            percent.is_finite().then_some((point.at, percent))
        })
        .collect::<Vec<_>>();
    let mut drops = 0;
    let mut percent = 0.0;
    let mut matched_tokens = 0.0;
    let mut matched_low = 0.0;
    let mut matched_high = 0.0;
    let mut matched_priced = true;
    let mut pending_tokens = 0.0;
    let mut pending_low = 0.0;
    let mut pending_high = 0.0;
    let mut pending_priced = true;
    for pair in readings.windows(2) {
        let [(from, before), (until, after)] = pair else {
            unreachable!()
        };
        if until <= from {
            continue;
        }
        if after < before {
            drops += 1;
            pending_tokens = 0.0;
            pending_low = 0.0;
            pending_high = 0.0;
            pending_priced = true;
            continue;
        }
        let delta = after - before;
        let begin = samples.partition_point(|(at, _)| at <= from);
        let finish = samples.partition_point(|(at, _)| at <= until);
        for (_, sample) in &samples[begin..finish] {
            pending_tokens += sample.token_usage.total.unwrap_or(0.0);
            if let Some((min, max)) = cost(sample, provider) {
                pending_low += min;
                pending_high += max;
            } else {
                pending_priced = false;
            }
        }
        if delta > 0.0 {
            percent += delta;
            matched_tokens += pending_tokens;
            matched_low += pending_low;
            matched_high += pending_high;
            matched_priced &= pending_priced;
            pending_tokens = 0.0;
            pending_low = 0.0;
            pending_high = 0.0;
            pending_priced = true;
        }
    }
    let has_samples = !cycle_samples.is_empty();
    let has_cost = has_samples && unknown.is_empty();
    CycleSummary {
        priced_sample_count,
        priced_cost_low_usd: (priced_sample_count > 0).then_some(low),
        priced_cost_high_usd: (priced_sample_count > 0).then_some(high),
        cache_write_tokens: cycle_samples.iter().map(|(_, sample)| sample.cache_write).sum(),
        start_at: start.to_rfc3339(),
        end_at: end.to_rfc3339(),
        token_usage: usage,
        cost_low_usd: has_cost.then_some(low),
        cost_high_usd: has_cost.then_some(high),
        models: models.into_iter().collect(),
        unknown_price_models: unknown.into_iter().collect(),
        sample_count: cycle_samples.len(),
        observed_from: readings.first().map(|(at, _)| at.to_rfc3339()),
        observed_until: readings.last().map(|(at, _)| at.to_rfc3339()),
        observed_percent: percent,
        tokens_per_percent: (percent > 0.0 && matched_tokens > 0.0)
            .then(|| matched_tokens / percent),
        cost_per_percent_low: (percent > 0.0 && matched_priced && matched_tokens > 0.0)
            .then(|| matched_low / percent),
        cost_per_percent_high: (percent > 0.0 && matched_priced && matched_tokens > 0.0)
            .then(|| matched_high / percent),
        quota_drops: drops,
    }
}

// 统一按 2026-10-24 官方标准短上下文价格估算，便于跨周期比较；不是订阅扣额公式或实际账单。
fn cost(sample: &TokenUsageSample, provider: &str) -> Option<(f64, f64)> {
    let model = sample.model.as_str();
    let (input_price, cached_price, output_price, write_low, write_high) = if provider == "codex" {
        let (input, cached, output) = match model {
            // https://developers.openai.com/api/docs/models/gpt-6.3-astra
            "gpt-6.3-astra" => (8.0, 0.4, 40.0),
            "gpt-6.1-sol" => (2.0, 0.1, 10.0),
            "gpt-6.1-terra" => (1.0, 0.05, 5.0),
            "gpt-6-sol" => (2.0, 0.2, 10.0),
            "gpt-6-astra" => (10.0, 1.0, 50.0),
            "gpt-6-luna" => (0.1, 0.01, 0.5),
            "gpt-5.6-sol" => (4.0, 0.4, 20.0),
            "gpt-5.6-terra" => (2.0, 0.2, 12.0),
            "gpt-5.6-luna" => (0.2, 0.02, 1.2),
            "gpt-5.5" => (5.0, 0.5, 30.0),
            "gpt-5.4" => (2.5, 0.25, 15.0),
            "gpt-5.3-codex" => (1.75, 0.175, 14.0),
            _ => return None,
        };
        (input, cached, output, input * 1.25, input * 2.5)
    } else {
        let (input, cached, output) = match model {
            "claude-opus-5-5" => (4.0, 0.2, 20.0),
            "claude-sonnet-5-5" => (2.0, 0.1, 10.0),
            "claude-fable-5-1" | "claude-mythos-5-1" => (10.0, 0.25, 50.0),
            "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" | "claude-opus-4-6"
            | "claude-opus-4-5" => (5.0, 0.5, 25.0),
            "claude-sonnet-5" => (2.0, 0.2, 10.0),
            "claude-sonnet-4-6" | "claude-sonnet-4-5" => (3.0, 0.3, 15.0),
            "claude-haiku-4-5" => (1.0, 0.1, 5.0),
            _ => return None,
        };
        (input, cached, output, input * 1.25, input * 2.0)
    };
    let input = sample.token_usage.input?;
    let cached = sample.token_usage.cached_input?;
    let output = sample.token_usage.output?;
    let uncached = input - cached - sample.cache_write;
    if uncached < 0.0 {
        return None;
    }
    let base = uncached * input_price + cached * cached_price + output * output_price;
    Some((
        (base + sample.cache_write * write_low) / 1_000_000.0,
        (base + sample.cache_write * write_high) / 1_000_000.0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codex_same_cycle_end_merges_within_sixty_seconds() {
        let base = at("2026-10-27T17:30:00Z");
        for offset in [-60, -7, 0, 7, 60] {
            assert!(
                same_cycle_end(base, base + Duration::seconds(offset), "codex"),
                "codex should merge the same window at {offset}s"
            );
        }
    }

    #[test]
    fn codex_same_cycle_end_does_not_merge_past_sixty_seconds_or_five_hours() {
        let base = at("2026-10-27T17:30:00Z");
        for offset in [-61, 61] {
            assert!(
                !same_cycle_end(base, base + Duration::seconds(offset), "codex"),
                "codex should not merge the same window at {offset}s"
            );
        }
        for offset in [-5, 5] {
            assert!(
                !same_cycle_end(base, base + Duration::hours(offset), "codex"),
                "codex should not merge a five-hour shift ({offset}h)"
            );
        }
    }

    #[test]
    fn claude_same_cycle_end_merges_only_within_the_same_second() {
        let base = at("2026-10-27T17:30:00Z");
        assert!(same_cycle_end(
            base + Duration::milliseconds(100),
            base + Duration::milliseconds(900),
            "claude"
        ));
        assert!(same_cycle_end(
            base + Duration::milliseconds(900),
            base + Duration::milliseconds(100),
            "claude"
        ));
        assert!(same_cycle_end(
            base,
            base + Duration::milliseconds(999),
            "claude"
        ));
        assert!(!same_cycle_end(
            base + Duration::milliseconds(999),
            base + Duration::seconds(1),
            "claude"
        ));
    }

    #[test]
    fn claude_same_cycle_end_does_not_inherit_the_codex_window_tolerance() {
        let base = at("2026-10-27T17:30:00Z");
        for offset in [-7, 7, -60, 60] {
            assert!(
                !same_cycle_end(base, base + Duration::seconds(offset), "claude"),
                "claude must keep the same-second rule at {offset}s"
            );
        }
        assert!(!same_cycle_end(
            base,
            base + Duration::hours(5),
            "claude"
        ));
    }

    #[test]
    fn claude_subsecond_reset_drift_keeps_one_cycle_and_original_timestamps() {
        let readings = [
            ("2026-10-27T12:41:44Z", 9, "2026-10-27T17:30:00.324557Z"),
            ("2026-10-27T12:43:44Z", 10, "2026-10-27T17:30:00.544046Z"),
            ("2026-10-27T12:45:44Z", 11, "2026-10-27T17:30:00.744046Z"),
        ];
        let points = readings.into_iter().map(|(at, used, reset)| serde_json::from_value(json!({
            "at":at, "windows":[{"id":"five_hour","label":"5 小时用量","used":used,"total":100,"resetAt":reset,"windowDurationMins":300}]
        })).unwrap()).collect::<Vec<Observation>>();
        let mut snapshot: UsageSnapshot = serde_json::from_value(json!({
            "provider":"claude","planName":"Claude","subscriptionExpiresAt":"",
            "windows":points.last().unwrap().windows,"tokenUsage":empty_token_usage(),
            "creditsRemaining":0,"creditsTotal":0,"resets":[],"updatedAt":readings[2].0,
            "sourcePath":"fixture","accountSource":"claudeMod"
        })).unwrap();
        let mut history = History::default();
        history.observations.insert("claude".into(), points);
        enrich(Path::new("unused"), &mut history, &mut snapshot, &[]).unwrap();
        assert!(snapshot.cycle_comparisons[0].previous.is_none());
        assert_eq!(snapshot.cycle_comparisons[0].current.observed_percent, 2.0);
        assert_eq!(snapshot.windows[0].reset_at, readings[2].2);
        let first = DateTime::parse_from_rfc3339(readings[0].2).unwrap().with_timezone(&Utc);
        let last = DateTime::parse_from_rfc3339(readings[2].2).unwrap().with_timezone(&Utc);
        assert!(same_cycle_end(first, last, "codex"));
    }

    #[test]
    fn previous_cycle_excludes_overlapping_reset_estimates() {
        let windows = |end: &str| json!([{"id":"five_hour","label":"5h","used":21,"total":100,
            "resetAt":end,"windowDurationMins":300}]);
        let now = "2026-12-18T12:57:00Z";
        let mut snapshot: UsageSnapshot = serde_json::from_value(json!({
            "provider":"codex","planName":"Plus","subscriptionExpiresAt":"",
            "windows":windows("2026-12-18T16:51:33Z"),"tokenUsage":empty_token_usage(),
            "creditsRemaining":0,"creditsTotal":0,"resets":[],"updatedAt":now,
            "sourcePath":"fixture","accountSource":"codexAppServer"
        })).unwrap();
        let mut history = History::default();
        let points = [("2026-12-18T11:00:00Z","2026-12-18T11:51:33Z"),
                      ("2026-12-18T12:12:00Z","2026-12-18T16:49:40Z"),
                      (now,"2026-12-18T16:51:33Z")].into_iter()
            .map(|(at, end)| serde_json::from_value(json!({"at":at,"windows":windows(end)})).unwrap())
            .collect();
        history.observations.insert("codex".into(), points);
        enrich(Path::new("unused"), &mut history, &mut snapshot, &[]).unwrap();
        let comparison = &snapshot.cycle_comparisons[0];
        assert_eq!(comparison.previous.as_ref().unwrap().end_at, comparison.current.start_at);
    }

    #[test]
    fn enrichment_skips_missing_quota_capacity_without_losing_real_growth() {
        let end = "2026-12-18T15:00:00Z";
        let window = |used: u32, total: u32| json!([{"id":"five_hour","label":"5h",
            "used":used,"total":total,"resetAt":end,"windowDurationMins":300}]);
        let now = "2026-12-18T12:00:00Z";
        let mut snapshot: UsageSnapshot = serde_json::from_value(json!({
            "provider":"codex","planName":"Plus","subscriptionExpiresAt":"",
            "windows":window(15, 100),"tokenUsage":empty_token_usage(),
            "creditsRemaining":0,"creditsTotal":0,"resets":[],"updatedAt":now,
            "sourcePath":"fixture","accountSource":"codexAppServer"
        })).unwrap();
        let mut history = History::default();
        let points = [("2026-12-18T10:30:00Z", 10, 100), (now, 15, 100)].map(|(at, used, total)| {
            serde_json::from_value(json!({"at":at,"windows":window(used, total)})).unwrap()
        });
        history.observations.insert("codex".into(), Vec::from(points));
        let mut bad = sample("2026-12-18T11:00:00Z");
        bad.windows = serde_json::from_value(window(1, 0)).unwrap();
        enrich(Path::new("unused"), &mut history, &mut snapshot, &[bad]).unwrap();
        let current = &snapshot.cycle_comparisons[0].current;
        assert_eq!(current.observed_percent, 5.0);
        assert_eq!(current.quota_drops, 0);
        assert_eq!(current.sample_count, 1); // Only the quota reading is invalid.
        assert_eq!(current.tokens_per_percent, Some(220_000.0));
    }

    fn sample(at: &str) -> TokenUsageSample {
        TokenUsageSample {
            timestamp: at.into(),
            model: "gpt-6.1-sol".into(),
            cache_write: 0.0,
            windows: Vec::new(),
            token_usage: TokenUsage {
                input: Some(1_000_000.0),
                cached_input: Some(500_000.0),
                output: Some(100_000.0),
                total: Some(1_100_000.0),
                reasoning_output: None,
                limit: None,
            },
        }
    }

    #[test]
    fn uses_model_price_and_counts_cached_input_once() {
        let mut sample = sample("2026-10-24T01:00:00Z");
        assert_eq!(cost(&sample, "codex"), Some((2.05, 2.05)));
        sample.model = "gpt-6.3-astra".into();
        assert_eq!(cost(&sample, "codex"), Some((8.2, 8.2)));
        sample.model = "gpt-6.1-terra".into();
        assert_eq!(cost(&sample, "codex"), Some((1.025, 1.025)));
        sample.model = "codex-auto-review".into();
        assert_eq!(cost(&sample, "codex"), None);
    }

    #[test]
    fn unknown_models_preserve_priced_subtotal_without_inventing_a_total() {
        let known = sample("2026-10-24T01:00:00Z");
        let mut unknown = sample("2026-10-24T02:00:00Z");
        unknown.model = "codex-auto-review".into();
        let start = at("2026-10-24T00:00:00Z");
        let summary = summarize(start, start + Duration::days(7), 10080, &[],
            &[(at(&known.timestamp), &known), (at(&unknown.timestamp), &unknown)], "codex");
        assert_eq!(summary.cost_low_usd, None);
        assert_eq!(summary.priced_cost_low_usd, Some(2.05));
        assert_eq!(summary.priced_sample_count, 1);
        assert_eq!(summary.token_usage.total, Some(2_200_000.0));
    }

    fn at(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn dsh_days_sums_four_fields_across_sessions_per_day() {
        let raw = json!({
            "version": 4,
            "sessions": {
                "abc": {
                    "days": {
                        "2026-12-18": {"totals": {"inputTokens": 1, "outputTokens": 2, "cacheReadTokens": 3, "cacheWriteTokens": 4}},
                        "2026-12-19": {"totals": {"inputTokens": 10, "outputTokens": 20, "cacheReadTokens": 30, "cacheWriteTokens": 40}}
                    }
                },
                "xyz": {
                    "days": {
                        "2026-12-18": {"totals": {"inputTokens": 100, "outputTokens": 200, "cacheReadTokens": 300, "cacheWriteTokens": 400}}
                    }
                }
            }
        });
        let days = dsh_days(raw.to_string().as_bytes()).unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days["2026-12-18"], 1010.0);
        assert_eq!(days["2026-12-19"], 100.0);
    }

    #[test]
    fn dsh_days_empty_days_produces_no_zero_entries() {
        let raw = json!({
            "version": 4,
            "sessions": {
                "abc": {"days": {}},
                "xyz": {"days": {}}
            }
        });
        let days = dsh_days(raw.to_string().as_bytes()).unwrap();
        assert!(days.is_empty());
    }

    #[test]
    fn dsh_days_rejects_missing_or_negative_totals() {
        let missing = json!({
            "version": 4,
            "sessions": {
                "abc": {
                    "days": {
                        "2026-12-18": {"totals": {"inputTokens": 1, "outputTokens": 2, "cacheReadTokens": 3}}
                    }
                }
            }
        });
        assert!(dsh_days(missing.to_string().as_bytes()).is_err());

        let negative = json!({
            "version": 4,
            "sessions": {
                "abc": {
                    "days": {
                        "2026-12-18": {"totals": {"inputTokens": -1, "outputTokens": 2, "cacheReadTokens": 3, "cacheWriteTokens": 4}}
                    }
                }
            }
        });
        assert!(dsh_days(negative.to_string().as_bytes()).is_err());
    }

    #[test]
    fn unknown_cache_ttl_returns_a_price_range() {
        let mut sample = sample("2026-10-24T01:00:00Z");
        sample.model = "claude-opus-5-5".into();
        sample.cache_write = 100_000.0;
        let (low, high) = cost(&sample, "claude").unwrap();
        assert!((low - 4.2).abs() < 0.000001);
        assert!((high - 4.5).abs() < 0.000001);
    }

    #[test]
    fn quota_drop_does_not_inflate_observed_capacity() {
        let end = "2026-10-25T00:00:00Z";
        let points = [("2026-10-24T00:00:00Z", 10), ("2026-10-24T01:00:00Z", 20), ("2026-10-24T02:00:00Z", 0), ("2026-10-24T03:00:00Z", 10)]
            .into_iter().map(|(at, used)| serde_json::from_value(json!({"at": at, "windows": [{"id":"weekly","label":"7天","used":used,"total":100,"resetAt":end,"windowDurationMins":10080}]})).unwrap()).collect::<Vec<Observation>>();
        let records = [
            sample("2026-10-24T01:00:00Z"),
            sample("2026-10-24T02:00:00Z"),
            sample("2026-10-24T03:00:00Z"),
        ];
        let timed = records
            .iter()
            .map(|sample| {
                (
                    DateTime::parse_from_rfc3339(&sample.timestamp)
                        .unwrap()
                        .with_timezone(&Utc),
                    sample,
                )
            })
            .collect::<Vec<_>>();
        let end = DateTime::parse_from_rfc3339(end)
            .unwrap()
            .with_timezone(&Utc);
        let summary = summarize(
            end - Duration::days(7),
            end,
            10080,
            &points.iter().map(QuotaPoint::from).collect::<Vec<_>>(),
            &timed,
            "codex",
        );
        assert_eq!(summary.sample_count, 3);
        assert_eq!(summary.quota_drops, 1);
        assert_eq!(summary.observed_percent, 20.0);
        assert_eq!(summary.tokens_per_percent, Some(110_000.0));
    }

    #[test]
    fn samples_at_reset_time_belong_to_the_next_cycle() {
        let record = sample("2026-10-24T00:00:00Z");
        let end = DateTime::parse_from_rfc3339(&record.timestamp)
            .unwrap()
            .with_timezone(&Utc);
        let summary = summarize(
            end - Duration::days(7),
            end,
            10080,
            &[],
            &[(end, &record)],
            "codex",
        );
        assert_eq!(summary.sample_count, 0);
        assert_eq!(summary.cost_low_usd, None);
    }

    #[test]
    fn rounded_quota_readings_keep_requests_until_the_meter_advances() {
        let end = "2026-10-25T00:00:00Z";
        let points = [("2026-10-24T00:00:00Z", 10), ("2026-10-24T01:00:00Z", 10), ("2026-10-24T02:00:00Z", 11), ("2026-10-24T03:00:00Z", 11)]
            .into_iter().map(|(at, used)| serde_json::from_value(json!({"at": at, "windows": [{"id":"weekly","label":"7天","used":used,"total":100,"resetAt":end,"windowDurationMins":10080}]})).unwrap()).collect::<Vec<Observation>>();
        let records = [sample("2026-10-24T01:00:00Z"), sample("2026-10-24T02:00:00Z"), sample("2026-10-24T03:00:00Z")];
        let timed = records.iter().map(|sample| (DateTime::parse_from_rfc3339(&sample.timestamp).unwrap().with_timezone(&Utc), sample)).collect::<Vec<_>>();
        let end = DateTime::parse_from_rfc3339(end).unwrap().with_timezone(&Utc);
        let summary = summarize(end - Duration::days(7), end, 10080, &points.iter().map(QuotaPoint::from).collect::<Vec<_>>(), &timed, "codex");
        assert_eq!(summary.observed_percent, 1.0);
        assert_eq!(summary.tokens_per_percent, Some(2_200_000.0));
        assert_eq!(summary.cost_per_percent_low, Some(4.1));
    }
}
