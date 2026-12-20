import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
type Row = { label: string; remaining: number | null; reset: string | null };
const stamp = new Intl.DateTimeFormat("zh-CN", { month:"2-digit", day:"2-digit", hour:"2-digit", minute:"2-digit", hour12:false });
function Line({ row, now }: { row: Row; now: number }) {
  const end = row.reset ? Date.parse(row.reset) : NaN;
  const expired = end <= now;
  const amount = row.remaining == null || expired ? "—" :
    row.remaining > 0 && row.remaining < 0.001 ? "<0.1%" :
    row.remaining < 1 && row.remaining > 0.999 ? ">99.9%" :
    (row.remaining * 100).toLocaleString("zh-CN", { maximumFractionDigits: 1 }) + "%";
  return <div className="other-line">
    <span title={row.label}>{row.label}</span><strong>{amount}</strong>
    <span>{expired ? "已到期 · 待更新" : Number.isFinite(end) ? stamp.format(end) + " 重置" : "重置时间未知"}</span>
  </div>;
}

function Antigravity({ now }: { now: number }) {
  const [rows, setRows] = useState<Row[]>([]);
  const [error, setError] = useState("");
  const [checked, setChecked] = useState(0);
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
        if (active) { setRows(next); setChecked(Date.now()); setError(""); }
      } catch (e) {
        if (active) { setRows([]); setError(String(e)); }
      } finally {
        if (active) { setBusy(false); timer = window.setTimeout(load, 300000); }
      }
    }
    void load();
    return () => { active = false; window.clearTimeout(timer); };
  }, [revision]);
  const groups = new Map<string, Row[]>();
  for (const row of rows) {
    const family = row.label.split(" ")[0];
    const id = JSON.stringify([family, row.remaining, row.reset]);
    if (!groups.has(id)) groups.set(id, []);
    groups.get(id)!.push(row);
  }
  return <section>
    <header><strong>Antigravity</strong><span>{busy ? "读取中…" : !error && checked ? stamp.format(checked) + " 更新" : ""}</span>
      <button disabled={busy} onClick={() => refresh(revision + 1)}>刷新</button></header>
    {notice.until > now && <p role="status" style={{color: "var(--accent)"}}>{notice.text}</p>}
    {error && <p role="status">{error}</p>}
    {Array.from(groups, ([id, group]) => {
      const first = group[0];
      if (group.length === 1) return <Line key={id} row={first} now={now} />;
      const label = first.label.split(" ")[0] + " · " + group.length + " 项";
      return <details key={id}><summary><Line row={{ ...first, label }} now={now} /></summary>
        <p>{group.map(r => r.label).join("、")}</p></details>;
    })}
    {!!rows.length && <p>显示模型剩余额度。余量和重置时间相同的同类模型合并，点击查看。</p>}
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
