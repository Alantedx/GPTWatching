import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import { ChevronDown, ChevronUp, Database, X } from "lucide-react";
import type { CycleSummary, ProviderComparison, UsageSnapshot } from "../shared/types";
import { desktopApi } from "./desktopApi";

type View = "cycle" | "providers";
type Metric = "quota" | "tokens" | "cost" | "efficiency";
type ChartItem = { label: string; value: number | null; upper: number | null; text: string; note?: string };
const tokens = new Intl.NumberFormat("zh-CN", { notation: "compact", maximumFractionDigits: 2 });
const dollars = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 2 });
const date = new Intl.DateTimeFormat("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false });
const metricOrder: Metric[] = ["quota", "tokens", "cost", "efficiency"];
const metrics: Record<Metric, { label: string; title: string; unit: string }> = {
  quota: { label: "额度消耗", title: "额度消耗", unit: "百分点" },
  tokens: { label: "Token", title: "Token 总量", unit: "本机记录" },
  cost: { label: "API 成本", title: "API 等价成本", unit: "美元 · 估算" },
  efficiency: { label: "单位耗额", title: "每百万 Token 耗额", unit: "百分点 · 越低越省" }
};

function count(value: number | null | undefined) { return value == null ? "--" : tokens.format(value); }
function cost(low: number | null | undefined, high: number | null | undefined) {
  if (low == null || high == null) return "--";
  const first = dollars.format(low);
  const last = dollars.format(high);
  return first === last ? first : `${first}–${last}`;
}
function cycleCost(cycle: CycleSummary | null | undefined) {
  if (!cycle || cycle.sampleCount === 0) return "--";
  if (cycle.costLowUsd != null) return cost(cycle.costLowUsd, cycle.costHighUsd);
  return (cycle.pricedSampleCount ?? 0) > 0 ? `${cost(cycle.pricedCostLowUsd, cycle.pricedCostHighUsd)}（部分）` : "--";
}
function range(cycle: CycleSummary | null | undefined) {
  return cycle ? `${date.format(new Date(cycle.startAt))} — ${date.format(new Date(cycle.endAt))}` : "暂无记录";
}

export function UsageAnalytics({ snapshot, view, onToggle }: {
  snapshot: UsageSnapshot; view: View | null; onToggle: () => void;
}) {
  const comparisons = snapshot.cycleComparisons ?? [];
  const current = comparisons[comparisons.length - 1]?.current;
  const total = current && current.sampleCount > 0 ? current.tokenUsage.total : null;
  return <div className="token-section"><div className="token-summary-grid">
    <button className={view === "cycle" ? "token-block is-expanded" : "token-block"} onClick={onToggle} aria-expanded={view === "cycle"}>
      <div className="token-title"><Database size={16} /><span>本周期 Token</span></div>
      <div className="token-total">{count(total)}</div>
      <div className="token-metrics"><span><small>输入</small><strong>{total == null ? "--" : count(current?.tokenUsage.input)}</strong></span><span><small>输出</small><strong>{total == null ? "--" : count(current?.tokenUsage.output)}</strong></span></div>
    </button>
    <button className={view === "cycle" ? "api-summary-card is-expanded" : "api-summary-card"} onClick={onToggle} aria-expanded={view === "cycle"}>
      <div className="api-summary-head"><span>API 等价成本</span>{view === "cycle" ? <ChevronUp size={15} /> : <ChevronDown size={15} />}</div>
      <strong className={current?.unknownPriceModels.length ? "has-price-gap" : ""} title={cycleCost(current)}>{cycleCost(current)}</strong>
      <small>{current?.unknownPriceModels.length ? "部分模型未收录单价" : "点击查看周期图表"}</small>
    </button>
  </div></div>;
}

export function UsageComparison({ agEnabled, dshEnabled, snapshot, view, onViewChange, contentRef }: {
  agEnabled: boolean; dshEnabled: boolean; snapshot: UsageSnapshot | null; view: View | null; onViewChange: (view: View | null) => void;
  contentRef: RefObject<HTMLDivElement | null>;
}) {
  const closeButton = useRef<HTMLButtonElement>(null);
  const open = view !== null;
  useEffect(() => {
    if (!open) return;
    const previousFocus = document.activeElement;
    closeButton.current?.focus();
    return () => { if (previousFocus instanceof HTMLElement) previousFocus.focus(); };
  }, [open]);
  if (!view) return null;
  return <div className="comparison-scrim" onClick={() => onViewChange(null)}>
  <section id="usage-comparison-panel" className="cycle-panel" role="dialog" aria-modal="true" aria-labelledby="comparison-title"
    onClick={(event) => event.stopPropagation()} onKeyDown={(event) => {
      if (event.key === "Escape") onViewChange(null);
      if (event.key === "Tab") {
        const controls = event.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled), summary");
        const first = controls[0];
        const last = controls[controls.length - 1];
        if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
        else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
      }
    }}><div ref={contentRef} className="comparison-content">
    <header className="comparison-head"><strong id="comparison-title">用量对比</strong><button ref={closeButton} onClick={() => onViewChange(null)} aria-label="关闭用量对比"><X size={18} /></button></header>
    <div className="analytics-view-tabs" role="group" aria-label="对比方式">
      <button aria-pressed={view === "cycle"} onClick={() => onViewChange("cycle")}>本周期 / 上周期</button>
      <button aria-pressed={view === "providers"} onClick={() => onViewChange("providers")}>Codex{agEnabled && " / Antigravity"}{dshEnabled && " / DSH"}</button>
    </div>
    {view === "providers" ? <CrossProviderComparison key={String(agEnabled)+String(dshEnabled)} agEnabled={agEnabled} dshEnabled={dshEnabled} /> : <CycleChart snapshot={snapshot} />}
  </div></section></div>;
}

function item(label: string, cycle: CycleSummary | null | undefined, metric: Metric): ChartItem {
  if (!cycle) return { label, value: null, upper: null, text: "暂无记录" };
  let value: number | null = null;
  let upper: number | null = null;
  let text = "未记录";
  let note: string | undefined;
  if (metric === "quota") {
    const observed = cycle.observedFrom && cycle.observedFrom !== cycle.observedUntil;
    if (observed && cycle.quotaDrops === 0) { value = cycle.observedPercent; text = `${value.toFixed(1)}%`; }
    else if (observed) {
      value = cycle.observedPercent;
      text = "+" + value.toFixed(1) + "%";
      note = "累计增长";
    } else text = "等待下次采样";
  } else if (metric === "tokens") {
    if (cycle.sampleCount > 0) { value = cycle.tokenUsage.total ?? null; text = count(value); }
    else text = "无 Token 记录";
  } else if (metric === "cost") {
    if (cycle.sampleCount > 0) {
      value = cycle.costLowUsd ?? cycle.pricedCostLowUsd ?? null;
      upper = cycle.costHighUsd ?? cycle.pricedCostHighUsd ?? null;
      text = value == null ? "暂无单价" : cost(value, upper);
      if (cycle.costLowUsd == null && value != null) note = "部分";
    }
  } else {
    value = cycle.tokensPerPercent ? 1_000_000 / cycle.tokensPerPercent : null;
    text = value == null ? "等待额度增长" : `${value.toFixed(2)}%`;
  }
  return { label, value, upper: upper ?? value, text, note };
}

function MetricTabs({ metric, onChange }: { metric: Metric; onChange: (metric: Metric) => void }) {
  return <div className="metric-tabs" role="group" aria-label="图表指标">{metricOrder.map((id) =>
    <button key={id} aria-pressed={metric === id} onClick={() => onChange(id)}>{metrics[id].label}</button>)}</div>;
}

function ComparisonBars({ metric, items }: { metric: Metric; items: ChartItem[] }) {
  const definition = metrics[metric];
  const max = Math.max(0, ...items.map((entry) => entry.upper ?? 0));
  const [first, second] = items;
  const a = first.value;
  const b = second.value;
  let verdict = "";
  if (items.length === 2 && a != null && b != null && !first.note && !second.note) {
    if (a === b) verdict = "两者相同";
    else {
      const higher = a > b ? first.label : second.label;
      const lower = Math.min(a, b);
      verdict = lower === 0 ? `${higher}消耗更多` : `${higher}为另一方的 ${(Math.max(a, b) / lower).toFixed(2)} 倍`;
    }
  }
  return <figure className="comparison-chart" aria-label={`${definition.title}对比柱状图`}>
    <figcaption><strong>{definition.title}</strong><span>{definition.unit}</span></figcaption>
    {items.map((entry, index) => <div className="chart-item" data-series={["first", "second", "third"][index]} key={entry.label}>
      <div className="chart-value"><span>{entry.label}</span><strong>{entry.text}{entry.note && <small>{entry.note}</small>}</strong></div>
      <div className={entry.value == null ? "chart-track is-missing" : "chart-track"} aria-hidden="true">
        {entry.value != null && max > 0 && <>
          <span className="chart-fill" style={{ width: `${entry.value / max * 100}%` }} />
          {entry.upper != null && entry.upper > entry.value && <span className="chart-range" style={{ left: `${entry.value / max * 100}%`, width: `${(entry.upper - entry.value) / max * 100}%` }} />}
        </>}
      </div>
    </div>)}
    {verdict && <p className="chart-verdict">{verdict}</p>}
  </figure>;
}

function DetailTable({ names, cycles }: { names: string[]; cycles: Array<CycleSummary | null | undefined> }) {
  const rows: Array<{ label: string; value: (cycle: CycleSummary) => string }> = [
    { label: "周期", value: range },
    { label: "Token 总量", value: (cycle) => cycle.sampleCount ? count(cycle.tokenUsage.total) : "--" },
    { label: "输入 / 输出", value: (cycle) => cycle.sampleCount ? `${count(cycle.tokenUsage.input)} / ${count(cycle.tokenUsage.output)}` : "--" },
    { label: "缓存读取 / 写入", value: (cycle) => cycle.sampleCount ? `${count(cycle.tokenUsage.cachedInput)} / ${count(cycle.cacheWriteTokens)}` : "--" },
    { label: "API 成本", value: cycleCost },
    { label: "每 1% 的 Token", value: (cycle) => count(cycle.tokensPerPercent) },
    { label: "每 1% 的 API 成本", value: (cycle) => cost(cycle.costPerPercentLow, cycle.costPerPercentHigh) },
    { label: "已观察额度消耗", value: (cycle) => cycle.observedFrom && cycle.observedFrom !== cycle.observedUntil ? `${cycle.observedPercent.toFixed(1)}%` : "采样不足" },
    { label: "额度回落", value: (cycle) => `${cycle.quotaDrops} 次` },
    { label: "模型", value: (cycle) => cycle.models.join("、") || "--" }
  ];
  return <table><thead><tr><th>明细</th>{names.map((name) => <th key={name}>{name}</th>)}</tr></thead><tbody>
    {rows.map((row) => <tr key={row.label}><th>{row.label}</th>{cycles.map((cycle, index) => <td key={index}>{cycle ? row.value(cycle) : "--"}</td>)}</tr>)}
  </tbody></table>;
}

function CycleChart({ snapshot }: { snapshot: UsageSnapshot | null }) {
  const [windowId, setWindowId] = useState<string | null>(null);
  const [metric, setMetric] = useState<Metric>("tokens");
  const comparisons = snapshot?.cycleComparisons ?? [];
  const selected = comparisons.find((entry) => entry.windowId === windowId) ?? comparisons[comparisons.length - 1];
  const cycles = [selected?.current, selected?.previous];
  return <div className="analytics-body">
    <div className="analytics-window-tabs" role="group" aria-label="额度窗口">{comparisons.map((entry) =>
      <button key={entry.windowId} aria-pressed={entry === selected} onClick={() => setWindowId(entry.windowId)}>{entry.label}</button>)}</div>
    <MetricTabs metric={metric} onChange={setMetric} />
    <ComparisonBars metric={metric} items={[item("本周期·进行中", cycles[0], metric), item("上周期", cycles[1], metric)]} />
    {selected && !selected.previous && <p className="chart-help">尚未记录上周期，跨过重置时间后可对比。</p>}
    {metric === "quota" && cycles.some(c => c?.quotaDrops) && <p className="chart-help">读数出现回落，仅累加增长部分，可能高于实际净消耗。详见下表。</p>}
    <details className="analytics-details"><summary>统计说明与明细</summary>
      <DetailTable names={["本周期", "上周期"]} cycles={cycles} />
      <p>进行中的本周期与完整上周期时长不同。单位耗额只使用已匹配到额度增长的请求。</p>
      <p>API 成本按官方标准短上下文单价估算；“部分”不含未定价请求，浅色条表示缓存写入的估算区间，不是实际账单。</p>
      {cycles.map((cycle, index) => cycle?.unknownPriceModels.length ? <p key={index}>未定价：{cycle.unknownPriceModels.join("、")}</p> : null)}
    </details>
    {snapshot?.provider === "codex" && <ResetBulletin />}
  </div>;
}

function CrossProviderComparison({ agEnabled, dshEnabled }: { agEnabled: boolean; dshEnabled: boolean }) {
  const [data, setData] = useState<ProviderComparison | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    let active = true;
    let inFlight = false;
    async function load() {
      if (inFlight) return;
      inFlight = true;
      try {
        const result = await desktopApi.getUsageComparison();
        if (active) { setData(result); setError(""); }
      } catch (error) { if (active) { setData(null); setError(String(error)); } }
      finally { inFlight = false; }
    }
    void load();
    const timer = window.setInterval(load, 60_000);
    return () => { active = false; window.clearInterval(timer); };
  }, []);
  if (error) return <div className="comparison-state" role="status"><strong>暂时无法对比</strong><p>{error}</p></div>;
  if (!data) return <div className="comparison-state" role="status">正在读取本机统计…</div>;
  return <TokenComparison data={data} agEnabled={agEnabled} dshEnabled={dshEnabled} />;
}

function TokenComparison({ data, agEnabled, dshEnabled }: { data: ProviderComparison; agEnabled: boolean; dshEnabled: boolean }) {
  const [rangeIndex, select] = useState(2);
  const rows = rangeIndex === 2 ? data.days : data.days.slice(rangeIndex, rangeIndex + 1);
  const labels = { codex: "Codex", antigravity: "Antigravity", dsh: "DSH" };
  const keys = (["codex", "antigravity", "dsh"] as const).filter(k => (k !== "dsh" || dshEnabled) && (k !== "antigravity" || agEnabled));
  const items = keys.map(key => {
    const values = rows.map(day => day[key]).filter((n): n is number => n != null);
    const value = values.length ? values.reduce((a, b) => a + b, 0) : null;
    return { label: labels[key], value, upper: value,
      text: value == null ? "暂无记录" : count(value),
      note: values.length && values.length < rows.length ? values.length + " 天有记录" : undefined };
  });
  return <div className="analytics-body">
    <div className="analytics-window-tabs" role="group" aria-label="统计日期">
      {["今天", "昨天", "近 7 天"].map((name, index) =>
        <button key={name} aria-pressed={rangeIndex === index} onClick={() => select(index)}>{name}</button>)}
    </div>
    <ComparisonBars items={items} metric="tokens" />
    <p className="chart-help">按本地日期合计，含缓存 Token。{dshEnabled && (data.updatedAt ? "DSH 缓存更新于 " + date.format(new Date(data.updatedAt)) + "，可能滞后。" : "DSH 缓存不可用。")}{agEnabled && data.antigravityError && " Antigravity：" + data.antigravityError}</p>
    <details className="analytics-details"><summary>每日明细</summary>
      <table className="provider-days"><thead><tr><th>日期</th>{keys.map(k => <th key={k}>{labels[k]}</th>)}</tr></thead>
        <tbody>{rows.map(row => <tr key={row.date}><th>{row.date.slice(5)}</th>
          {keys.map(k => <td key={k}>{row[k]?.toLocaleString() ?? "—"}</td>)}
        </tr>)}</tbody></table>
      <p>缺少记录的日期不计入合计。仅含本机可读取的记录，不代表账号额度或模型效率。</p>
    </details>
  </div>;
}

type Bulletin = {
  checked: number;
  failed: boolean;
  event: null | { time: string; validUntil: string; sourceUrl: string; sourcePublishedAt?: string | null; targetWindowText: string };
};

function useBulletin() {
  const [data, setData] = useState<Bulletin | null>(null);
  useEffect(() => {
    let active = true;
    let timer = 0;
    async function readCache() {
      let delay = 60000;
      try {
        const result = await invoke<Bulletin | null>("reset_bulletin");
        if (!result?.checked) delay = 3000;
        if (result?.event) {
          const at = Date.parse(result.event.time);
          const now = Date.now();
          for (const boundary of [at - 72 * 60 * 60 * 1000, at, Date.parse(result.event.validUntil)]) {
            if (boundary > now) delay = Math.min(delay, boundary - now + 10);
          }
        }
        if (active) setData(result);
      } catch {
        if (active) setData({ checked: 0, failed: true, event: null });
      }
      if (active) timer = window.setTimeout(readCache, delay);
    }
    void readCache();
    return () => { active = false; window.clearTimeout(timer); };
  }, []);
  return data;
}

export function ResetAlert({ onOpen }: { onOpen: () => void }) {
  const data = useBulletin();
  const event = data?.event;
  if (!event || data.failed) return null;
  const at = Date.parse(event.time);
  const now = Date.now();
  if (!(at > now && at - now <= 72 * 60 * 60 * 1000 && Date.parse(event.validUntil) > now)) return null;
  const title = "额外重置预告 · " + date.format(new Date(at)) + " · 查看详情";
  return <button type="button" className="reset-alert" title={title} aria-label={title}
    onClick={onOpen}>额外重置</button>;
}

function ResetBulletin() {
  const data = useBulletin();
  const event = data?.event;
  const expired = event && Date.parse(event.validUntil) <= Date.now();
  const deadline = event && /\bby\b/i.test(event.targetWindowText);
  const text = event ? expired ? "预告时间已过，待确认" :
    (deadline ? "预计不晚于 " : "预计 ") + date.format(new Date(event.time))
    : data?.failed ? "暂时无法获取" : data?.checked ? "暂无新预告" : "正在检查…";
  return <aside className="reset-bulletin" aria-label="额外重置预告">
    <div><strong>额外重置预告</strong><b>{text}</b></div>
    {event && <div className="notice-byline" title={event.sourceUrl}>
      {event.sourcePublishedAt ? `Tibo 在 ${date.format(new Date(event.sourcePublishedAt))} 发布于 X` : "Tibo 发布于 X · 原帖时间未提供"}
    </div>}
    <div><span>NextReset{data?.failed ? " · 更新失败" : ""}</span>
      <span>{data?.checked ? date.format(new Date(data.checked * 1000)) + " 检查" : "每 12 小时检查"}</span>
    </div>
    {event && !expired && <small>当地时间 · {data?.failed ? "上次缓存，" : ""}适用范围以官方公告为准</small>}
  </aside>;
}
