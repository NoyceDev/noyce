import { Select, SelectOption } from '../ui/Select';
import { useCallback, useEffect, useId, useState, type KeyboardEvent } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { LoadingState, SkRows } from '../ui/Skeleton';
import { SectionHelp } from '../ui/SectionHelp';
import { SshPanel } from './RemoteSession';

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

type Platform = 'android' | 'ios' | 'ssh';

/** One line per tab: what the target is and what it needs, in plain words. */
const PLATFORMS: { id: Platform; label: string; what: string; help: string }[] = [
  { id: 'android', label: 'Android', what: 'Android devices', help: 'Read recent logs and the on-screen layout from an Android phone or emulator. Needs adb (Android platform tools) and USB debugging turned on.' },
  { id: 'ios', label: 'iOS', what: 'iOS Simulators', help: "Launch your app and read its logs in an iOS Simulator. Needs a Mac with Xcode and your app's bundle ID." },
  { id: 'ssh', label: 'SSH', what: 'SSH targets', help: 'Run agents on a machine you reach over SSH: add it, press Test, then pick it under Runs on in the message box. Noyce uses your own SSH config and keys. You can also forward a port to open a dev server running there.' },
];

export function DeviceSection({ source, onOpenDevice, deviceOpen = false }: { source: Source; onOpenDevice?: () => void; deviceOpen?: boolean }) {
  const uid = useId();
  const [open, setOpen] = useState(false);
  const [platform, setPlatform] = useState<Platform>('android');
  const [sshRefresh, setSshRefresh] = useState(0);
  const [devices, setDevices] = useState<AndroidDevice[] | null>(null);
  const [serial, setSerial] = useState('');
  const [bundleId, setBundleId] = useState('');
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
    } else if (platform === 'ios') {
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
    } else {
      // The SSH panel loads its own list and reports while it loads.
      setSshRefresh((n) => n + 1);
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
        action,
      }, 'android_action_ack', 15000);
      if (action === 'logs' && Array.isArray(reply.lines)) {
        setOutput((reply.lines as string[]).slice(-10).join('\n') || 'No log lines.');
      } else if (action === 'ui_tree') {
        const nodes = Array.isArray(reply.nodes) ? reply.nodes : [];
        setOutput(nodes.length > 0 ? JSON.stringify(nodes, null, 2).slice(0, 400) : 'Empty UI tree.');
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
        bundle_id: bundleId.trim() || undefined,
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

  const tabIndex = PLATFORMS.findIndex((p) => p.id === platform);
  const current = PLATFORMS[tabIndex];
  const choosePlatform = (next: Platform) => { setPlatform(next); setOutput(''); };
  const onTabKey = (e: KeyboardEvent<HTMLButtonElement>) => {
    const last = PLATFORMS.length - 1;
    const next = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? (tabIndex === last ? 0 : tabIndex + 1)
      : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? (tabIndex === 0 ? last : tabIndex - 1)
        : e.key === 'Home' ? 0 : e.key === 'End' ? last : -1;
    if (next < 0) return;
    e.preventDefault();
    choosePlatform(PLATFORMS[next].id);
    document.getElementById(`${uid}-tab-${PLATFORMS[next].id}`)?.focus();
  };

  return (
    <div>
      {onOpenDevice && (
        <button type="button" className="ov-row" aria-pressed={deviceOpen} title="Open the framed Device pane for Android and iOS Simulator" onClick={onOpenDevice}>
          <Icon name="phone" /><span className="grow">Device</span>
          <span className="meta">{deviceOpen ? 'Open' : 'Phone / Simulator'}</span>
          <Icon name="forward" size={14} />
        </button>
      )}
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="apps" /><span className="grow">SSH &amp; targets</span>
        <span className="meta">{current.label}</span>
        <Icon name={open ? 'chevronDown' : 'chevronRight'} size={14} />
      </button>
      {open && (
        <div className="ov-sec-body">
          <SectionHelp doc="devices-and-targets" topic="Devices">
            Let agents test on things outside this window: phones, simulators and remote machines. Pick a type to see what it needs.
          </SectionHelp>
          <div className="dev-tabs-row">
            <div className="dev-tabs" role="tablist" aria-label="Device type">
              {PLATFORMS.map((p) => (
                <button
                  key={p.id}
                  id={`${uid}-tab-${p.id}`}
                  type="button"
                  role="tab"
                  className="dev-tab"
                  aria-selected={platform === p.id}
                  aria-controls={`${uid}-panel`}
                  tabIndex={platform === p.id ? 0 : -1}
                  onKeyDown={onTabKey}
                  onClick={() => choosePlatform(p.id)}
                >
                  {p.label}
                </button>
              ))}
            </div>
            <button type="button" className="icon-btn dev-refresh" aria-label={`Refresh ${current.what}`} title={`Refresh ${current.what}`} disabled={loading} onClick={loadDevices}>
              <Icon name="refresh" size={14} />
            </button>
          </div>
          <div className="dev-panel" role="tabpanel" id={`${uid}-panel`} aria-labelledby={`${uid}-tab-${platform}`}>
            <p className="dev-tab-help">{current.help}</p>
            <LoadingState
              loading={loading}
              error={error}
              what={current.what}
              onRetry={loadDevices}
              compact
              skeleton={<SkRows n={2} />}
            />
            {platform === 'android' && (
              <>
                {unavailable && <p className="dev-note">{unavailable}</p>}
                {devices && devices.length === 0 && !unavailable && !error && (
                  <p className="dev-note">No Android phone or emulator is connected. Plug in a phone with USB debugging on, or start an emulator, then press Refresh.</p>
                )}
                {devices && devices.length > 0 && (
                  <>
                    <div className="ov-field">
                      <label className="ov-field-label" htmlFor={`${uid}-android`}>Device</label>
                      <Select id={`${uid}-android`} aria-label="Device" value={serial} onValueChange={setSerial}>
                        {devices.map((d) => (
                          <SelectOption key={d.serial} value={d.serial}>{d.model ? `${d.model} · ` : ''}{d.serial} ({d.kind}, {d.state})</SelectOption>
                        ))}
                      </Select>
                    </div>
                    <div className="ov-actions">
                      <button type="button" className="btn sm outline" disabled={!serial} onClick={() => { void runAndroid('logs'); }}>Show recent logs</button>
                      <button type="button" className="btn sm outline" disabled={!serial} onClick={() => { void runAndroid('ui_tree'); }}>Show screen layout</button>
                    </div>
                  </>
                )}
              </>
            )}
            {platform === 'ios' && (
              <>
                {iosUnsupported && <p className="dev-note">{iosUnsupported}</p>}
                {!iosUnsupported && sims && sims.length === 0 && !error && (
                  <p className="dev-note">No iOS Simulators found. Create one in Xcode, then press Refresh.</p>
                )}
                {sims && sims.length > 0 && (
                  <>
                    <div className="ov-field">
                      <label className="ov-field-label" htmlFor={`${uid}-sim`}>Simulator</label>
                      <Select id={`${uid}-sim`} aria-label="Simulator" value={udid} onValueChange={setUdid}>
                        {sims.map((s) => (
                          <SelectOption key={s.udid} value={s.udid}>{s.name} ({s.state})</SelectOption>
                        ))}
                      </Select>
                    </div>
                    <div className="ov-field">
                      <label className="ov-field-label" htmlFor={`${uid}-bundle`}>App bundle ID</label>
                      <input id={`${uid}-bundle`} type="text" value={bundleId} onChange={(e) => setBundleId(e.target.value)} placeholder="com.example.myapp" spellCheck={false} autoCapitalize="off" />
                    </div>
                    <div className="ov-actions">
                      <button type="button" className="btn sm outline" disabled={!udid || !bundleId.trim()} aria-describedby={!bundleId.trim() ? `${uid}-bundle-hint` : undefined} onClick={() => { void runIos('launch'); }}>Launch app</button>
                      <button type="button" className="btn sm outline" disabled={!udid} onClick={() => { void runIos('logs'); }}>Show recent logs</button>
                    </div>
                    {!bundleId.trim() && <p className="ov-field-hint" id={`${uid}-bundle-hint`}>Enter the bundle ID to launch the app.</p>}
                  </>
                )}
              </>
            )}
            {platform === 'ssh' && <SshPanel source={source} refreshKey={sshRefresh} onLoading={setLoading} />}
            {output && <pre className="dev-output" tabIndex={0} role="region" aria-label="Device output">{output}</pre>}
          </div>
        </div>
      )}
    </div>
  );
}
