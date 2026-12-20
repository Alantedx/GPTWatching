import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { desktopApi } from "./desktopApi";

type Row = { label: string; remaining: number | null; reset: string | null };
type Note = { percent: string; time: string };
const periods = ["5 小时", "每周"];
const key = "gemini.manual.v1";
const blank = (): Note[] => periods.map(() => ({ percent: "", time: "" }));
const stamp = new Intl.DateTimeFormat("zh-CN", { month:"2-digit", day:"2-digit", hour:"2-digit", minute:"2-digit", hour12:false });
function readNotes(): { notes: Note[]; saved: number } {
  try {
    const record = JSON.parse(localStorage.getItem(key) ?? "null");
    if (record?.notes?.length === 2 && Number.isFinite(record.saved) &&
        record.notes.every((n: Note) => typeof n.percent === "string" && typeof n.time === "string")) return record;
  } catch { /* Storage may be disabled. Never substitute sample data. */ }
  return { notes: blank(), saved: 0 };
}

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

function Gemini({ now }: { now: number }) {
  const [record, setRecord] = useState(readNotes);
  const [draft, setDraft] = useState<Note[] | null>(null);
  const [error, setError] = useState("");
  const editing = draft !== null;
  useEffect(() => {
    if (!editing) return;
    void desktopApi.setSettingsOpen(true).catch(console.error);
    return () => { void desktopApi.setSettingsOpen(false).catch(console.error); };
  }, [editing]);
  function save(notes: Note[]) {
    if (notes.some(n => n.time && !(Date.parse(n.time) > Date.now()))) {
      setError("请填写未来的重置时间，或留空。"); return;
    }
    const next = { notes, saved: notes.some(n => n.percent || n.time) ? Date.now() : 0 };
    try {
      localStorage.setItem(key, JSON.stringify(next));
      setRecord(next); setDraft(null); setError("");
    } catch { setError("本机保存失败"); }
  }
  return <section>
    <header><strong>Gemini 应用</strong><span>手动记录 {record.saved ? stamp.format(record.saved) : ""}</span>
      <button onClick={() => { setDraft(editing ? null : record.notes); setError(""); }}>{editing ? "取消" : "录入"}</button></header>
    {draft ? <form onSubmit={e => { e.preventDefault(); save(draft); }}>
      <p>填写剩余百分比和本地重置时间。未知项可留空，清空后保存即删除。</p>
      {draft.map((n, i) => {
        const update = (change: Partial<Note>) => setDraft(draft.map((v, j) => i === j ? { ...v, ...change } : v));
        return <div className="manual-row" key={i}><span>{periods[i]}</span>
          <input type="number" min="0" max="100" step="any" placeholder="剩余 %" aria-label={periods[i] + "剩余百分比"} value={n.percent} onChange={e=>update({percent:e.target.value})}/>
          <input type="datetime-local" aria-label={periods[i] + "重置时间"} value={n.time} onChange={e=>update({time:e.target.value})}/>
        </div>;
      })}
      {error && <p role="alert">{error}</p>}<button type="submit">保存到本机</button>
    </form> : record.saved ? record.notes.map((n,i) =>
      <Line key={i} now={now} row={{label:periods[i], remaining:n.percent === "" ? null : Number(n.percent)/100, reset:n.time || null}}/>) :
      <p>暂无自动数据。请在 gemini.google.com → 设置 → 使用限额查看。</p>}
  </section>;
}

export function GoogleUsage() {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 15000);
    return () => window.clearInterval(timer);
  }, []);
  return <div className="google-usage"><Antigravity now={now}/><Gemini now={now}/></div>;
}
