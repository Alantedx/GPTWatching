import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import type { AppSettings, MonitorOption } from "../shared/types";
import { desktopApi } from "./desktopApi";

export function DisplaySettings({ settings, onChange, onClose }: {
  settings: AppSettings;
  onChange: (settings: AppSettings) => void;
  onClose: () => void;
}) {
  const [monitors, setMonitors] = useState<MonitorOption[]>([]);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const closeButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let mounted = true;
    const previousFocus = document.activeElement;
    void desktopApi.setSettingsOpen(true).catch((error) => setError(String(error)));
    closeButton.current?.focus();
    async function load() {
      try {
        const options = await desktopApi.getMonitors();
        if (mounted) setMonitors(options);
      } catch (error) {
        if (mounted) setError(String(error));
      } finally { if (mounted) setLoading(false); }
    }
    void load();
    const timer = window.setInterval(load, 5000);
    return () => {
      mounted = false;
      window.clearInterval(timer);
      void desktopApi.setSettingsOpen(false).catch(console.error);
      if (previousFocus instanceof HTMLElement) previousFocus.focus();
    };
  }, []);

  async function save(operation: () => Promise<AppSettings>) {
    setSaving(true);
    setError("");
    try { onChange(await operation()); }
    catch (error) { setError(String(error)); }
    finally { setSaving(false); }
  }

  const missingMonitor = settings.selectedMonitor !== null && !monitors.some((monitor) => monitor.id === settings.selectedMonitor);
  return (
    <div className="settings-scrim" onClick={onClose}>
      <section className="display-settings" role="dialog" aria-modal="true" aria-labelledby="settings-title"
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.key === "Escape") onClose();
          if (event.key === "Tab") {
            const controls = event.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled), select:not(:disabled)");
            const target = event.shiftKey ? controls[controls.length - 1] : controls[0];
            const boundary = event.shiftKey ? controls[0] : controls[controls.length - 1];
            if (document.activeElement === boundary) { event.preventDefault(); target?.focus(); }
          }
        }}>
        <header><strong id="settings-title">显示设置</strong><button ref={closeButton} onClick={onClose} aria-label="关闭设置"><X size={17} /></button></header>
        <label htmlFor="display-monitor">显示在哪个屏幕</label>
        <select id="display-monitor" value={settings.selectedMonitor ?? ""} disabled={loading || saving}
          onChange={(event) => { const id = event.target.value || null; void save(() => desktopApi.setSelectedMonitor(id)); }}>
          <option value="">跟随主屏</option>
          {missingMonitor && <option value={settings.selectedMonitor ?? ""}>已选显示器未连接（暂用主屏）</option>}
          {monitors.map((monitor) => <option key={monitor.id} value={monitor.id}>{monitor.label}</option>)}
        </select>
        <p>悬浮条和展开面板一起移动。断开时暂用主屏，重连后恢复。</p>
        <div className="dsh-connection">
          <label htmlFor="ag-monitoring">启用 Antigravity 监控</label>
          <select id="ag-monitoring" value={settings.antigravityMonitoringEnabled ? "on" : "off"} disabled={saving}
            onChange={(event) => { const enabled = event.target.value === "on"; void save(() => desktopApi.setAntigravityMonitoringEnabled(enabled)); }}>
            <option value="off">关闭</option>
            <option value="on">开启</option>
          </select>
          <p>显示额度、重置提醒和本机 Token 用量。退出应用后保留最近 7 天的用量快照。</p>
        </div>
        <div className="dsh-connection">
          <label htmlFor="dsh-monitoring">启用 DSH 监控</label>
          <select id="dsh-monitoring" value={settings.dshMonitoringEnabled ? "on" : "off"} disabled={saving}
            onChange={(event) => { const enabled = event.target.value === "on"; void save(() => desktopApi.setDshMonitoringEnabled(enabled)); }}>
            <option value="off">关闭</option>
            <option value="on">开启</option>
          </select>
          <p>开启后，可在「用量对比」查看 DSH 的本机 Token 统计。关闭后停止读取 DSH 缓存。</p>
        </div>
        {saving && <p role="status">正在保存…</p>}
        {error && <p className="settings-error" role="alert">{error}</p>}
      </section>
    </div>
  );
}
