import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { SkRows } from '../ui/Skeleton';

interface AndroidDevice {
  serial: string;
  state: string;
  kind: string;
  model?: string | null;
}

export function DeviceSection({ source }: { source: Source }) {
  const [open, setOpen] = useState(false);
  const [devices, setDevices] = useState<AndroidDevice[] | null>(null);
  const [serial, setSerial] = useState('');
  const [pkg, setPkg] = useState('dev.gnomcode.app');
  const [unavailable, setUnavailable] = useState('');
  const [error, setError] = useState('');
  const [output, setOutput] = useState('');
  const [loading, setLoading] = useState(false);

  const loadDevices = useCallback(() => {
    setLoading(true);
    setError('');
    setUnavailable('');
    source.command({ type: 'android_devices' }, 'android_devices', 10000)
      .then((reply) => {
        if (typeof reply.unavailable === 'string' && reply.unavailable) {
          setUnavailable(reply.unavailable);
          setDevices([]);
          return;
        }
        const list = Array.isArray(reply.devices) ? (reply.devices as AndroidDevice[]) : [];
        setDevices(list);
        if (typeof reply.default_serial === 'string' && reply.default_serial) {
          setSerial((prev) => prev || String(reply.default_serial));
        } else if (list[0]?.serial) {
          setSerial((prev) => prev || list[0].serial);
        }
      })
      .catch((cause) => {
        setError(cause instanceof Error ? cause.message : 'Could not discover Android devices');
        setDevices((prev) => prev ?? []);
      })
      .finally(() => setLoading(false));
  }, [source]);

  useEffect(() => {
    if (open) loadDevices();
  }, [open, loadDevices]);

  const runAction = async (action: 'logs' | 'ui_tree') => {
    if (!serial) return;
    setError('');
    setOutput('');
    try {
      const reply = await source.command({
        type: 'android_action',
        serial,
        package: pkg.trim(),
        action,
      }, 'android_action_ack', 15000);
      if (action === 'logs' && Array.isArray(reply.lines)) {
        setOutput((reply.lines as string[]).slice(-10).join('\n') || 'No log lines.');
      } else if (action === 'ui_tree') {
        setOutput(String(reply.xml || 'UI tree captured.').slice(0, 400));
      }
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Android action failed');
    }
  };

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="apps" /><span className="grow">Devices</span>
        <span className="meta">Android</span>
      </button>
      {open && (
        <div style={{ display: 'grid', gap: 8, padding: '6px 4px 10px' }}>
          <div className="row" style={{ gap: 6, alignItems: 'center' }}>
            <strong className="small grow">Android (ADB)</strong>
            <button type="button" className="btn sm" disabled={loading} onClick={loadDevices}>Refresh</button>
          </div>
          {loading && devices === null && <SkRows n={2} />}
          {unavailable && <p className="ov-empty">{unavailable}</p>}
          {error && <p className="error" role="alert" style={{ margin: 0 }}>{error}</p>}
          {devices && devices.length === 0 && !unavailable && !error && (
            <p className="ov-empty">No Android devices or emulators connected.</p>
          )}
          {devices && devices.length > 0 && (
            <>
              <select aria-label="Android device" style={{ minHeight: 28 }} value={serial} onChange={(e) => setSerial(e.target.value)}>
                {devices.map((d) => (
                  <option key={d.serial} value={d.serial}>
                    {d.serial} ({d.kind}, {d.state})
                  </option>
                ))}
              </select>
              <input type="text" aria-label="Owned test package" value={pkg} onChange={(e) => setPkg(e.target.value)} placeholder="dev.gnomcode.app" />
              <div className="row" style={{ gap: 6 }}>
                <button type="button" className="btn sm" disabled={!serial} onClick={() => { void runAction('logs'); }}>Logs</button>
                <button type="button" className="btn sm" disabled={!serial} onClick={() => { void runAction('ui_tree'); }}>UI tree</button>
              </div>
              {output && <pre style={{ margin: 0, fontSize: '0.78em', overflow: 'auto', maxHeight: 110 }}>{output}</pre>}
            </>
          )}
        </div>
      )}
    </div>
  );
}
