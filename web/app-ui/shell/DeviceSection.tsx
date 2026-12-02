import { Select, SelectOption } from '../ui/Select';
import { useCallback, useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { LoadingState, SkRows } from '../ui/Skeleton';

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

interface DesktopWindow {
  window_id: string;
  title: string;
  process_name: string;
}

interface SshTarget {
  id: string;
  host: string;
  user?: string | null;
  port?: number | null;
  cwd: string;
}

interface SshTunnel {
  id: string;
  target_id: string;
  host: string;
  local_port: number;
  remote_port: number;
  status: 'active' | 'stale';
}

interface CloudEnv {
  id: string;
  provider: string;
  region: string;
  state: 'active' | 'orphaned' | 'torn_down';
  cost_basis: string;
  estimated_hourly_usd: number;
  access_bind: string;
}

interface McpGatewayItem {
  id: string;
  server: string;
  tool: string;
  risk: string;
  summary: string;
  status: string;
}

export function DeviceSection({ source }: { source: Source }) {
  const [open, setOpen] = useState(false);
  const [platform, setPlatform] = useState<'android' | 'ios' | 'desktop' | 'ssh' | 'cloud' | 'mcp'>('android');
  const [cloudEnvs, setCloudEnvs] = useState<CloudEnv[] | null>(null);
  const [cloudPreview, setCloudPreview] = useState<string>('');
  const [mcpItems, setMcpItems] = useState<McpGatewayItem[] | null>(null);
  const [mcpPreview, setMcpPreview] = useState<string>('');
  const [sshTargets, setSshTargets] = useState<SshTarget[] | null>(null);
  const [sshTunnels, setSshTunnels] = useState<SshTunnel[]>([]);
  const [sshHost, setSshHost] = useState('');
  const [sshUser, setSshUser] = useState('');
  const [sshCwd, setSshCwd] = useState('/workspace');
  const [sshTargetId, setSshTargetId] = useState('');
  const [localPort, setLocalPort] = useState('18080');
  const [remotePort, setRemotePort] = useState('3000');
  const [devices, setDevices] = useState<AndroidDevice[] | null>(null);
  const [serial, setSerial] = useState('');
  const [pkg, setPkg] = useState('dev.gnomcode.app');
  const [sims, setSims] = useState<IosSimulator[] | null>(null);
  const [udid, setUdid] = useState('');
  const [iosUnsupported, setIosUnsupported] = useState('');
  const [windows, setWindows] = useState<DesktopWindow[] | null>(null);
  const [winId, setWinId] = useState('');
  const [winCapNote, setWinCapNote] = useState('');
  const [winAuthorized, setWinAuthorized] = useState(false);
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
    } else if (platform === 'desktop') {
      source.command({ type: 'desktop_qa_windows' }, 'desktop_qa_windows', 10000)
        .then((reply) => {
          const cap = reply.capability as { supported?: boolean; note?: string } | undefined;
          setWinCapNote(cap?.note || '');
          const list = Array.isArray(reply.windows) ? (reply.windows as DesktopWindow[]) : [];
          setWindows(list);
          if (list[0]?.window_id) setWinId((prev) => prev || list[0].window_id);
        })
        .catch((cause) => {
          setError(cause instanceof Error ? cause.message : 'Could not list desktop windows');
          setWindows((prev) => prev ?? []);
        })
        .finally(() => setLoading(false));
    } else if (platform === 'ssh') {
      source.command({ type: 'ssh_targets' }, 'ssh_targets', 10000)
        .then((reply) => {
          const list = Array.isArray(reply.targets) ? (reply.targets as SshTarget[]) : [];
          setSshTargets(list);
          setSshTunnels(Array.isArray(reply.tunnels) ? (reply.tunnels as SshTunnel[]) : []);
          if (list[0]?.id) setSshTargetId((prev) => prev || list[0].id);
        })
        .catch((cause) => {
          setError(cause instanceof Error ? cause.message : 'Could not load SSH targets');
          setSshTargets((prev) => prev ?? []);
        })
        .finally(() => setLoading(false));
    } else if (platform === 'cloud') {
      source.command({ type: 'cloud_env_list' }, 'cloud_env_list', 10000)
        .then((reply) => {
          const list = Array.isArray(reply.envs) ? (reply.envs as CloudEnv[]) : [];
          setCloudEnvs(list);
        })
        .catch((cause) => {
          setError(cause instanceof Error ? cause.message : 'Could not load cloud environments');
          setCloudEnvs((prev) => prev ?? []);
        })
        .finally(() => setLoading(false));
    } else {
      source.command({ type: 'mcp_gateway_list' }, 'mcp_gateway_list', 10000)
        .then((reply) => {
          const list = Array.isArray(reply.items) ? (reply.items as McpGatewayItem[]) : [];
          setMcpItems(list);
        })
        .catch((cause) => {
          setError(cause instanceof Error ? cause.message : 'Could not load MCP gateway items');
          setMcpItems((prev) => prev ?? []);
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

  const authorizeWindow = async () => {
    const win = windows?.find((w) => w.window_id === winId);
    if (!win) return;
    setError('');
    try {
      await source.command({
        type: 'desktop_qa_authorize',
        window_id: win.window_id,
        window_title: win.title,
        process_name: win.process_name,
      }, 'desktop_qa_authorized', 5000);
      setWinAuthorized(true);
      setOutput(`Authorized ${win.title} for 10 minutes.`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not authorize window');
    }
  };

  const captureWindow = async () => {
    setError('');
    try {
      const reply = await source.command({
        type: 'desktop_qa_action',
        action: 'capture',
      }, 'desktop_qa_action_ack', 5000);
      setOutput(`Captured scoped window ${String(reply.window_id || '')}.`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Desktop QA capture failed');
    }
  };

  const emergencyStopWindow = async () => {
    setError('');
    try {
      await source.command({ type: 'desktop_qa_stop', emergency: true }, 'desktop_qa_stopped', 5000);
      setWinAuthorized(false);
      setOutput('Emergency stop triggered. Desktop QA revoked.');
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not stop Desktop QA');
    }
  };

  const saveSshTarget = async (): Promise<boolean> => {
    setError('');
    try {
      const reply = await source.command({
        type: 'ssh_target_save',
        host: sshHost.trim(),
        user: sshUser.trim() || undefined,
        cwd: sshCwd.trim(),
      }, 'ssh_target_saved', 5000);
      const list = Array.isArray(reply.targets) ? (reply.targets as SshTarget[]) : [];
      setSshTargets(list);
      const saved = reply.target as SshTarget | undefined;
      if (saved?.id) setSshTargetId(saved.id);
      setSshHost('');
      setOutput(`Saved SSH target ${saved?.host || ''}.`);
      return true;
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not save SSH target');
      return false;
    }
  };

  const openSshTunnel = async (): Promise<boolean> => {
    if (!sshTargetId) return false;
    setError('');
    try {
      await source.command({
        type: 'ssh_tunnel_open',
        target_id: sshTargetId,
        local_port: Number(localPort),
        remote_port: Number(remotePort),
      }, 'ssh_tunnel_opened', 10000);
      loadDevices();
      return true;
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not open loopback tunnel');
      return false;
    }
  };

  const closeSshTunnel = async (id: string) => {
    setError('');
    try {
      await source.command({ type: 'ssh_tunnel_close', id }, 'ssh_tunnel_closed', 5000);
      loadDevices();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not close tunnel');
    }
  };

  const previewCloudEnv = async () => {
    setError('');
    try {
      const reply = await source.command({ type: 'cloud_env_preview', provider: 'sandbox', region: 'iad', ttl_minutes: 60, budget_usd: 0.5 }, 'cloud_env_preview', 5000);
      setCloudPreview(`EST $${String(reply.estimated_total_usd ?? '0.08')}/60m · bind ${String(reply.access_bind ?? '127.0.0.1')} · ${String(reply.retained_data ?? '')}`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not preview cloud sandbox');
    }
  };

  const provisionCloudEnv = async () => {
    setError('');
    try {
      await source.command({ type: 'cloud_env_provision', idempotency_key: `ui-${crypto.randomUUID().slice(0, 12)}`, provider: 'sandbox', region: 'iad', ttl_minutes: 60, budget_usd: 0.5 }, 'cloud_env_provisioned', 5000);
      loadDevices();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not provision cloud sandbox');
    }
  };

  const teardownCloudEnv = async (id: string) => {
    setError('');
    try {
      await source.command({ type: 'cloud_env_teardown', id }, 'cloud_env_torn_down', 5000);
      loadDevices();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not tear down cloud sandbox');
    }
  };

  const previewMcpRegistration = async () => {
    setError('');
    try {
      const reply = await source.command({ type: 'mcp_preview_registration', agent: 'claude', server_name: 'gnomcode' }, 'mcp_preview_registration', 5000);
      setMcpPreview(`Apply via CLI: ${String(reply.apply_command ?? 'gnomcode integrate claude --mcp')}`);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not preview MCP registration');
    }
  };

  const authorizeMcpItem = async (id: string, allow: boolean) => {
    setError('');
    try {
      await source.command({ type: 'mcp_gateway_authorize', id, allow }, 'mcp_gateway_authorized', 5000);
      loadDevices();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Could not decide MCP gateway request');
    }
  };

  return (
    <div>
      <button type="button" className="ov-row" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <Icon name="apps" /><span className="grow">Devices</span>
        <span className="meta">{platform === 'android' ? 'Android' : platform === 'ios' ? 'iOS' : platform === 'ssh' ? 'SSH' : platform === 'cloud' ? 'Cloud' : platform === 'mcp' ? 'MCP' : 'Desktop'}</span>
      </button>
      {open && (
        <div style={{ display: 'grid', gap: 8, padding: '6px 4px 10px' }}>
          <div className="row" style={{ gap: 'var(--s2)', alignItems: 'center', flexWrap: 'wrap' }}>
            <button type="button" className="btn sm" aria-pressed={platform === 'android'} onClick={() => { setPlatform('android'); setOutput(''); }}>Android</button>
            <button type="button" className="btn sm" aria-pressed={platform === 'ios'} onClick={() => { setPlatform('ios'); setOutput(''); }}>iOS</button>
            <button type="button" className="btn sm" aria-pressed={platform === 'desktop'} onClick={() => { setPlatform('desktop'); setOutput(''); }}>Desktop</button>
            <button type="button" className="btn sm" aria-pressed={platform === 'ssh'} onClick={() => { setPlatform('ssh'); setOutput(''); }}>SSH</button>
            <button type="button" className="btn sm" aria-pressed={platform === 'cloud'} onClick={() => { setPlatform('cloud'); setOutput(''); }}>Cloud</button>
            <button type="button" className="btn sm" aria-pressed={platform === 'mcp'} onClick={() => { setPlatform('mcp'); setOutput(''); }}>MCP</button>
            <span className="grow" />
            <button type="button" className="btn sm" disabled={loading} onClick={loadDevices}>Refresh</button>
          </div>
          <LoadingState
            loading={loading}
            error={error}
            what={platform === 'android' ? 'Android devices' : platform === 'ios' ? 'iOS Simulators' : platform === 'ssh' ? 'SSH targets' : platform === 'cloud' ? 'cloud environments' : platform === 'mcp' ? 'MCP approvals' : 'desktop windows'}
            onRetry={loadDevices}
            compact
            skeleton={<SkRows n={2} />}
          />
          {platform === 'android' && (
            <>
              {unavailable && <p className="ov-empty">{unavailable}</p>}
              {devices && devices.length === 0 && !unavailable && !error && (
                <p className="ov-empty">No Android devices or emulators connected.</p>
              )}
              {devices && devices.length > 0 && (
                <>
                  <Select aria-label="Android device" style={{ minHeight: 28 }} value={serial} onValueChange={setSerial}>
                    {devices.map((d) => (
                      <SelectOption key={d.serial} value={d.serial}>{d.serial} ({d.kind}, {d.state})</SelectOption>
                    ))}
                  </Select>
                  <input type="text" aria-label="Owned test package" value={pkg} onChange={(e) => setPkg(e.target.value)} placeholder="dev.gnomcode.app" />
                  <div className="row" style={{ gap: 'var(--s2)' }}>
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
                  <Select aria-label="iOS Simulator" style={{ minHeight: 28 }} value={udid} onValueChange={setUdid}>
                    {sims.map((s) => (
                      <SelectOption key={s.udid} value={s.udid}>{s.name} ({s.state})</SelectOption>
                    ))}
                  </Select>
                  <input type="text" aria-label="Owned bundle ID" value={pkg} onChange={(e) => setPkg(e.target.value)} placeholder="dev.gnomcode.app" />
                  <div className="row" style={{ gap: 'var(--s2)' }}>
                    <button type="button" className="btn sm" disabled={!udid} onClick={() => { void runIos('launch'); }}>Launch</button>
                    <button type="button" className="btn sm" disabled={!udid} onClick={() => { void runIos('logs'); }}>Logs</button>
                  </div>
                </>
              )}
            </>
          )}
          {platform === 'desktop' && (
            <>
              {winCapNote && <p className="faint small" style={{ margin: 0 }}>{winCapNote}</p>}
              {windows && windows.length === 0 && !error && (
                <p className="ov-empty">No eligible desktop test windows found.</p>
              )}
              {windows && windows.length > 0 && (
                <>
                  <Select aria-label="Desktop test window" style={{ minHeight: 28 }} value={winId} onValueChange={(nextValue) => { setWinId(nextValue); setWinAuthorized(false); }}>
                    {windows.map((w) => (
                      <SelectOption key={w.window_id} value={w.window_id}>{w.title} ({w.process_name})</SelectOption>
                    ))}
                  </Select>
                  <div className="row" style={{ gap: 'var(--s2)', flexWrap: 'wrap' }}>
                    <button type="button" className="btn sm" disabled={!winId} onClick={() => { void authorizeWindow(); }}>Authorize 10m</button>
                    {winAuthorized && (
                      <>
                        <button type="button" className="btn sm" onClick={() => { void captureWindow(); }}>Capture</button>
                        <button type="button" className="btn sm" onClick={() => { void emergencyStopWindow(); }}>Emergency stop</button>
                      </>
                    )}
                  </div>
                </>
              )}
            </>
          )}
          {platform === 'ssh' && (
            <>
              <div style={{ display: 'grid', gap: 'var(--s2)' }}>
                <input type="text" aria-label="SSH host" value={sshHost} onChange={(e) => setSshHost(e.target.value)} placeholder="devbox.example.com" />
                <div className="row" style={{ gap: 'var(--s2)' }}>
                  <input type="text" aria-label="SSH user" value={sshUser} onChange={(e) => setSshUser(e.target.value)} placeholder="user (optional)" style={{ flex: 1 }} />
                  <input type="text" aria-label="Remote workspace path" value={sshCwd} onChange={(e) => setSshCwd(e.target.value)} placeholder="/workspace" style={{ flex: 1 }} />
                </div>
                <button type="button" className="btn sm" disabled={!sshHost.trim()} onClick={() => { void saveSshTarget(); }}>Add SSH target</button>
              </div>
              {sshTargets && sshTargets.length > 0 && (
                <>
                  <Select aria-label="Saved SSH target" style={{ minHeight: 28 }} value={sshTargetId} onValueChange={setSshTargetId}>
                    {sshTargets.map((t) => (
                      <SelectOption key={t.id} value={t.id}>{t.user ? `${t.user}@${t.host}` : t.host} ({t.cwd})</SelectOption>
                    ))}
                  </Select>
                  <div className="row" style={{ gap: 'var(--s2)' }}>
                    <input type="number" aria-label="Local loopback port" value={localPort} onChange={(e) => setLocalPort(e.target.value)} style={{ width: 90 }} />
                    <input type="number" aria-label="Remote port" value={remotePort} onChange={(e) => setRemotePort(e.target.value)} style={{ width: 90 }} />
                    <button type="button" className="btn sm" disabled={!sshTargetId} onClick={() => { void openSshTunnel(); }}>Forward 127.0.0.1</button>
                  </div>
                </>
              )}
              {sshTunnels.map((tun) => (
                <div key={tun.id} className="row" style={{ gap: 'var(--s2)', alignItems: 'center' }}>
                  <span className="grow small">127.0.0.1:{tun.local_port} -&gt; {tun.host}:{tun.remote_port} ({tun.status})</span>
                  <button type="button" className="btn sm" onClick={() => { void closeSshTunnel(tun.id); }}>Close</button>
                </div>
              ))}
            </>
          )}
          {platform === 'cloud' && (
            <>
              <div className="row" style={{ gap: 'var(--s2)', flexWrap: 'wrap' }}>
                <button type="button" className="btn sm" onClick={() => { void previewCloudEnv(); }}>Preview cost &amp; TTL</button>
                <button type="button" className="btn sm" onClick={() => { void provisionCloudEnv(); }}>Provision sandbox</button>
              </div>
              {cloudPreview && <p className="faint small" style={{ margin: 0 }}>{cloudPreview}</p>}
              {(cloudEnvs || []).filter((e) => e.state !== 'torn_down').map((env) => (
                <div key={env.id} className="row" style={{ gap: 'var(--s2)', alignItems: 'center' }}>
                  <span className="grow small">{env.provider} ({env.region}) · {env.state} · {env.cost_basis.toUpperCase()}</span>
                  <button type="button" className="btn sm" onClick={() => { void teardownCloudEnv(env.id); }}>Teardown</button>
                </div>
              ))}
            </>
          )}
          {platform === 'mcp' && (
            <>
              <div className="row" style={{ gap: 'var(--s2)', flexWrap: 'wrap' }}>
                <button type="button" className="btn sm" onClick={() => { void previewMcpRegistration(); }}>Preview registration</button>
              </div>
              {mcpPreview && <p className="faint small" style={{ margin: 0 }}>{mcpPreview}</p>}
              {mcpItems && mcpItems.length === 0 && !error && (
                <p className="ov-empty">No pending MCP tool approvals.</p>
              )}
              {(mcpItems || []).map((item) => (
                <div key={item.id} className="row" style={{ gap: 'var(--s2)', alignItems: 'center' }}>
                  <span className="grow small">{item.summary} ({item.status})</span>
                  {item.status === 'pending' && (
                    <>
                      <button type="button" className="btn sm" onClick={() => { void authorizeMcpItem(item.id, true); }}>Approve</button>
                      <button type="button" className="btn sm" onClick={() => { void authorizeMcpItem(item.id, false); }}>Deny</button>
                    </>
                  )}
                </div>
              ))}
            </>
          )}
          {output && <pre style={{ margin: 0, fontSize: '0.78em', overflow: 'auto', maxHeight: 110 }}>{output}</pre>}
        </div>
      )}
    </div>
  );
}
