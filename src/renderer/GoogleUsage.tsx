import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
type Row = { label: string; remaining: number | null; reset: string | null };
const cacheKey = "antigravity.quota.v1";
type Snapshot = { rows: Row[]; checked: number };
function loadSnapshot(): Snapshot | null {
  try {
    const value = JSON.parse(localStorage.getItem(cacheKey) ?? "null");
    if (!Number.isSafeInteger(value?.checked) || value.checked <= 0 ||
        !Array.isArray(value.rows) || !value.rows.length ||
        !value.rows.every((r: Row) => typeof r?.label === "string" &&
          (r.remaining === null || (Number.isFinite(r.remaining) && r.remaining >= 0 && r.remaining <= 1)) &&
          (r.reset === null || (typeof r.reset === "string" && Number.isFinite(Date.parse(r.reset)))))) return null;
    return value;
  } catch {
    return null;
  }
}

const stamp = new Intl.DateTimeFormat("zh-CN", { month:"2-digit", day:"2-digit", hour:"2-digit", minute:"2-digit", hour12:false });
function Line({ row, now }: { row: Row; now: number }) {
  const end = row.reset ? Date.parse(row.reset) : NaN;
  const expired = end <= now;
  const amount = row.remaining == null || expired ? "—" :
    row.remaining > 0 && row.remaining < 0.01 ? "<1%" :
    row.remaining < 1 && row.remaining > 0.99 ? ">99%" :
    (row.remaining * 100).toLocaleString("zh-CN", { maximumFractionDigits: 0 }) + "%";
  return <div className="other-line">
    <span title={row.label}>{row.label}</span><strong>{amount}</strong>
    <span>{expired ? stamp.format(end) + " 已到期" : Number.isFinite(end) ? stamp.format(end) + " 重置" : "重置时间未知"}</span>
  </div>;
}

function Antigravity({ now }: { now: number }) {
  const [snapshot, setSnapshot] = useState(loadSnapshot);
  const [saveFailed, setSaveFailed] = useState(false);
  const rows = snapshot?.rows ?? [];
  const [error, setError] = useState("");

  const [busy, setBusy] = useState(true);
  const [revision, refresh] = useState(0);
  const [notice, setNotice] = useState({ text: "", until: 0 });
  useEffect(() => {
    if (!window.__TAURI_INTERNALS__) return;
    const listener = listen<string>("antigravity-reset-due", ({ payload }) => {
      setNotice({ text: payload, until: Date.now() + 15 * 60000 });
      refresh(previous => previous + 1);
    });
    return () => { void listener.then(stop => stop()).catch(console.error); };
  }, []);
  useEffect(() => {
    let active = true;
    let timer = 0;
    async function load() {
      setBusy(true);
      try {
        const next = await invoke<Row[]>("antigravity_quota");
        if (!active) return;
        if (!next.length) throw new Error("暂无额度记录");
        const fresh = { rows: next, checked: Date.now() };
        setSnapshot(fresh);
        setError("");
        try {
          localStorage.setItem(cacheKey, JSON.stringify(fresh));
          setSaveFailed(false);
        } catch {
          setSaveFailed(true);
        }
      } catch (e) {
        if (active) setError(String(e));
      } finally {
        if (active) { setBusy(false); timer = window.setTimeout(load, 300000); }
      }
    }
    void load();
    return () => { active = false; window.clearTimeout(timer); };
  }, [revision]);
  return <section>
    <header><strong>Antigravity</strong><span>{busy ? "读取中…" : snapshot ? stamp.format(snapshot.checked) + (error ? " 快照" : " 更新") : ""}</span>
      <button disabled={busy} onClick={() => refresh(revision + 1)}>刷新</button></header>
    {notice.until > now && <p role="status" style={{color: "var(--accent)"}}>{notice.text}</p>}
    {error && <p role="status" title={error}>{snapshot ? "暂未连接，显示上次成功读取的额度。" : error}</p>}
    {saveFailed && <p role="status">本地保存失败，重启后可能无法显示本次快照。</p>}
    {rows.map(row => <Line key={row.label} row={row} now={now} />)}
  </section>;
}

export function GoogleUsage() {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 15000);
    return () => window.clearInterval(timer);
  }, []);
  return <div className="google-usage"><Antigravity now={now}/></div>;
}
