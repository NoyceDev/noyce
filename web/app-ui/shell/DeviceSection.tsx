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

interface IosSimulator {
  udid: string;
  name: string;
  state: string;
  runtime: string;
}

export function DeviceSection({ source }: { source: Source }) {
  const [open, setOpen] = useState(false);
  const [platform, setPlatform] = useState<'android' | 'ios'>('android');
  const [devices, setDevices] = useState<AndroidDevice[] | null>(null);
  const [serial, setSerial] = useState('');
  const [pkg, setPkg] = useState('dev.gnomcode.app');
  const [sims, setSims] = useState<IosSimulator[] | null>(null);
  const [udid, setUdid] = useState('');
  const [iosUnsupported, setIosUnsupported] = useState('');
  const [unavailable, setUnavailable] = useState('');
  const [error, setError] = useState('');
  const [output, setOutput] = useState('');
  const [loading, setLoading] = useState(false);

  const loadDevices = useCallback(() => {
    setLoading(true);
    setError('');
    setUnavailable('');
    setIosUnsupported('');
    if (platform === 'android') {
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
    } else {
      source.command({ type: 'ios_simulators' }, 'ios_simulators', 10000)
        .then((reply) => {
          if (reply.supported === false && typeof reply.unavailable === 'string') {
            setIosUnsupported(reply.unavailable);
            setSims([]);
            return;
          }
          const list = Array.isArray(reply.simulators) ? (reply.simulators as IosSimulator[]) : [];
          setSims(list);
          if (typeof reply.default_udid === 'string' && reply.default_udid) {
            setUdid((prev) => prev || String(reply.default_udid));
          } else if (list[0]?.udid) {
            setUdid((prev) => prev || list[0].udid);
          }
        })
        .catch((cause) => {
          setError(cause instanceof Error ? cause.message : 'Could not discover iOS simulators');
          setSims((prev) => prev ?? []);
        })
        .finally(() => setLoading(false));
    }
  }, [source, platform]);

  useEffect(() => {
    if (open) loadDevices();
  }, [open, loadDevices]);

  const runAndroid = async (action: 'logs' | 'ui_tree') => {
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

  const runIos = async (action: 'launch' | 'logs') => {
    if (!udid) return;
    setError('');
    setOutput('');
    try {
      const reply = await source.command({
        type: 'ios_action',
        udid,
        bundle_id: pkg.trim(),
        action,
      }, 'ios_action_ack', 15000);
      if (action === 'logs' && Array.isArray(reply.lines)) {
        setOutput((reply.lines as string[]).slice(-10).join('\n') || 'No log lines.');
      } else {
        setOutput(String(reply.output || 'Launched in iOS Simulator.'));
      }
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'iOS Simulator action failed');
    }
  };

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="apps" /><span className="grow">Devices</span>
        <span className="meta">{platform === 'android' ? 'Android' : 'iOS'}</span>
      </button>
      {open && (
        <div style={{ display: 'grid', gap: 8, padding: '6px 4px 10px' }}>
          <div className="row" style={{ gap: 6, alignItems: 'center' }}>
            <button type="button" className="btn sm" aria-pressed={platform === 'android'} onClick={() => { setPlatform('android'); setOutput(''); }}>Android</button>
            <button type="button" className="btn sm" aria-pressed={platform === 'ios'} onClick={() => { setPlatform('ios'); setOutput(''); }}>iOS</button>
            <span className="grow" />
            <button type="button" className="btn sm" disabled={loading} onClick={loadDevices}>Refresh</button>
          </div>
          {loading && <SkRows n={2} />}
          {error && <p className="error" role="alert" style={{ margin: 0 }}>{error}</p>}
          {platform === 'android' && (
            <>
              {unavailable && <p className="ov-empty">{unavailable}</p>}
              {devices && devices.length === 0 && !unavailable && !error && (
                <p className="ov-empty">No Android devices or emulators connected.</p>
              )}
              {devices && devices.length > 0 && (
                <>
                  <select aria-label="Android device" style={{ minHeight: 28 }} value={serial} onChange={(e) => setSerial(e.target.value)}>
                    {devices.map((d) => (
                      <option key={d.serial} value={d.serial}>{d.serial} ({d.kind}, {d.state})</option>
                    ))}
                  </select>
                  <input type="text" aria-label="Owned test package" value={pkg} onChange={(e) => setPkg(e.target.value)} placeholder="dev.gnomcode.app" />
                  <div className="row" style={{ gap: 6 }}>
                    <button type="button" className="btn sm" disabled={!serial} onClick={() => { void runAndroid('logs'); }}>Logs</button>
                    <button type="button" className="btn sm" disabled={!serial} onClick={() => { void runAndroid('ui_tree'); }}>UI tree</button>
                  </div>
                </>
              )}
            </>
          )}
          {platform === 'ios' && (
            <>
              {iosUnsupported && <p className="ov-empty">{iosUnsupported}</p>}
              {!iosUnsupported && sims && sims.length === 0 && !error && (
                <p className="ov-empty">No iOS Simulators available.</p>
              )}
              {sims && sims.length > 0 && (
                <>
                  <select aria-label="iOS Simulator" style={{ minHeight: 28 }} value={udid} onChange={(e) => setUdid(e.target.value)}>
                    {sims.map((s) => (
                      <option key={s.udid} value={s.udid}>{s.name} ({s.state})</option>
                    ))}
                  </select>
                  <input type="text" aria-label="Owned bundle ID" value={pkg} onChange={(e) => setPkg(e.target.value)} placeholder="dev.gnomcode.app" />
                  <div className="row" style={{ gap: 6 }}>
                    <button type="button" className="btn sm" disabled={!udid} onClick={() => { void runIos('launch'); }}>Launch</button>
                    <button type="button" className="btn sm" disabled={!udid} onClick={() => { void runIos('logs'); }}>Logs</button>
                  </div>
                </>
              )}
            </>
          )}
          {output && <pre style={{ margin: 0, fontSize: '0.78em', overflow: 'auto', maxHeight: 110 }}>{output}</pre>}
        </div>
      )}
    </div>
  );
}
