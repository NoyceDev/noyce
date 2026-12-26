import { useCallback, useEffect, useId, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode, type WheelEvent } from 'react';
import type { Chat, Source } from '../data/source';
import { Icon } from './Icon';
import { EmptyState } from './Primitives';
import { SkRows } from './Skeleton';
import { Select, SelectOption } from './Select';
import { SectionHelp } from './SectionHelp';
import { createVideoChunker, mapSurfacePointer, streamFallbackNote, streamFallbackReason, selectStreamMode, summarizeReadiness } from './device-pane.mjs';

interface AndroidDevice {
  serial: string;
  state: string;
  kind: string;
  model?: string | null;
  /** Attached over wireless debugging, so it can be disconnected. */
  wireless?: boolean;
}

interface IosSimulator {
  udid: string;
  name: string;
  state: string;
  runtime: string;
}

interface ReadinessItem {
  id: string;
  label: string;
  state: 'ok' | 'missing' | 'failed' | 'fallback';
  fix?: string;
}

interface UiNode {
  id?: string;
  class?: string;
  text?: string;
  content_desc?: string;
  bounds?: [number, number, number, number];
  clickable?: boolean;
}

interface AgentActivity {
  action: string;
  x?: number;
  y?: number;
}

type DeviceKind = 'android' | 'ios';

export function DevicePane({
  source,
  chat,
  onClose,
  layoutControl,
  onToast,
  onScreenshot,
}: {
  source: Source;
  chat: Chat;
  onClose: () => void;
  layoutControl: ReactNode;
  onToast?: (message: string) => void;
  /** Opens a screenshot as a picture, to save it or send part of it to the agent. */
  onScreenshot?: (dataUrl: string) => void;
}) {
  const uid = useId();
  const [kind, setKind] = useState<DeviceKind>('android');
  const [androidDevices, setAndroidDevices] = useState<AndroidDevice[]>([]);
  const [iosSims, setIosSims] = useState<IosSimulator[]>([]);
  const [iosSupported, setIosSupported] = useState(true);
  const [iosMessage, setIosMessage] = useState('');
  const [deviceId, setDeviceId] = useState('');
  const [targetApp, setTargetApp] = useState('');
  const [foregroundApp, setForegroundApp] = useState<string | null>(null);
  const [live, setLive] = useState(true);
  const [streamFailed, setStreamFailed] = useState(false);
  // Why live video fell back to screenshots, in plain words.
  const [streamNote, setStreamNote] = useState('');
  // Read by the readiness request, so the daemon logs the reason without re-creating callbacks.
  const streamNoteRef = useRef('');
  streamNoteRef.current = streamNote;
  const [fps, setFps] = useState(0);
  const [frameSrc, setFrameSrc] = useState('');
  const [dims, setDims] = useState({ width: 1080, height: 2340, rotation: 0 });
  const [manualRotation, setManualRotation] = useState(0);
  const [blackFrame, setBlackFrame] = useState(false);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);

  const [readiness, setReadiness] = useState<ReadinessItem[]>([]);
  const [showSetup, setShowSetup] = useState(false);
  const [setupMode, setSetupMode] = useState<'usb' | 'wifi'>('usb');
  const [pairHost, setPairHost] = useState('');
  const [pairCode, setPairCode] = useState('');
  const [connectHost, setConnectHost] = useState('');
  const [wifiMethod, setWifiMethod] = useState<'qr' | 'code'>('qr');
  // Pair device with QR code: the daemon's code and where the flow is, in plain words.
  const [qr, setQr] = useState<{ name: string; svg: string } | null>(null);
  const [qrStatus, setQrStatus] = useState('');
  const qrRun = useRef(0);
  const qrNameRef = useRef('');
  qrNameRef.current = qr?.name ?? '';

  const [drawer, setDrawer] = useState<'none' | 'logs' | 'tree'>('none');
  const [logs, setLogs] = useState<string[]>([]);
  const [logsNote, setLogsNote] = useState('');
  const [crashLine, setCrashLine] = useState<string | null>(null);
  const [uiNodes, setUiNodes] = useState<UiNode[]>([]);
  const [agentActivity, setAgentActivity] = useState<AgentActivity | null>(null);
  const [ripple, setRipple] = useState<{ x: number; y: number } | null>(null);

  const surfaceRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const dragStartRef = useRef<{ x: number; y: number } | null>(null);

  // A phone or browser over Remote may only watch the screen and take screenshots; the desktop
  // refuses every other device command from it (remote_device_refusal in the daemon).
  // The website demo shows the desktop's pane, with screenshots for frames (it has no video stream).
  const isRemote = !source.demo && (source.kind === 'account' || (typeof window !== 'undefined' && window.location.hostname !== '127.0.0.1' && window.location.hostname !== 'localhost'));
  const hasWebCodecs = !source.demo && typeof window !== 'undefined' && 'VideoDecoder' in window;
  const mode = selectStreamMode({ kind, isRemote, hasWebCodecs, streamFailed });

  // Only the newest read lands: an older answer (a slow refresh) is dropped.
  const deviceRead = useRef(0);
  const [looked, setLooked] = useState(false);
  const refreshDevices = useCallback(async () => {
    const mine = ++deviceRead.current;
    setLoading(true);
    setError('');
    try {
      const [andRes, iosRes] = await Promise.all([
        source.command({ type: 'android_devices' }, 'android_devices', 10000).catch((e: unknown): Record<string, unknown> => ({ unavailable: `Could not list Android devices: ${e instanceof Error ? e.message : String(e)}`, devices: [] })),
        // A failed request says nothing about the platform: only the daemon's own answer marks iOS unsupported.
        source.command({ type: 'ios_simulators' }, 'ios_simulators', 10000).catch((e: unknown): Record<string, unknown> => ({ failed: `Could not list iOS Simulators: ${e instanceof Error ? e.message : String(e)}`, simulators: [] })),
      ]);
      if (mine !== deviceRead.current) return;
      const devs = Array.isArray(andRes.devices) ? (andRes.devices as AndroidDevice[]) : [];
      setAndroidDevices(devs);
      if (typeof andRes.unavailable === 'string' && andRes.unavailable) {
        setError(andRes.unavailable);
      } else if (typeof iosRes.failed === 'string') {
        setError(iosRes.failed);
      }
      const sims = Array.isArray(iosRes.simulators) ? (iosRes.simulators as IosSimulator[]) : [];
      setIosSims(sims);
      setIosSupported(iosRes.supported !== false);
      if (typeof iosRes.unavailable === 'string') setIosMessage(iosRes.unavailable);

      if (!deviceId) {
        if (typeof andRes.default_serial === 'string' && andRes.default_serial) {
          setKind('android');
          setDeviceId(andRes.default_serial);
        } else if (devs[0]?.serial) {
          setKind('android');
          setDeviceId(devs[0].serial);
        } else if (typeof iosRes.default_udid === 'string' && iosRes.default_udid) {
          setKind('ios');
          setDeviceId(iosRes.default_udid);
        }
      }
    } finally {
      if (mine === deviceRead.current) { setLoading(false); setLooked(true); }
    }
  }, [source, deviceId]);

  const refreshReadiness = useCallback(async (appOverride?: string) => {
    const app = (appOverride ?? targetApp).trim();
    try {
      const res = await source.command({
        type: 'device_readiness',
        kind,
        device_id: deviceId || undefined,
        target_app: app || undefined,
        stream_error: kind === 'android' && streamNoteRef.current ? streamNoteRef.current : undefined,
      }, 'device_readiness', 12000);
      const items = Array.isArray(res.items) ? (res.items as ReadinessItem[]) : [];
      setReadiness(items);
      setForegroundApp(typeof res.foreground_app === 'string' && res.foreground_app ? res.foreground_app : null);
    } catch {
      // Ignore transient readiness errors.
    }
  }, [source, kind, deviceId, targetApp]);

  const bindToChat = useCallback(async (nextKind: DeviceKind, nextId: string, nextApp: string) => {
    if (!nextId || isRemote) return;
    try {
      await source.command({
        type: 'device_bind',
        session_id: chat.id,
        kind: nextKind,
        device_id: nextId,
        target_app: nextApp.trim() || undefined,
        repo_root: chat.project || undefined,
      }, 'device_binding', 5000);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Failed to bind device');
    }
  }, [source, chat.id, chat.project, isRemote]);

  useEffect(() => {
    void refreshDevices();
  }, [refreshDevices]);

  const prevTargetKeyRef = useRef<string>('');
  // Readiness is read with no device too: it is what says how to connect one.
  useEffect(() => {
    const devKey = `${kind}:${deviceId}`;
    const deviceChanged = prevTargetKeyRef.current !== devKey;
    prevTargetKeyRef.current = devKey;
    const delay = deviceChanged ? 0 : 250;
    const timer = window.setTimeout(() => {
      if (deviceId) void bindToChat(kind, deviceId, targetApp);
      void refreshReadiness(targetApp);
    }, delay);
    return () => window.clearTimeout(timer);
  }, [kind, deviceId, targetApp, bindToChat, refreshReadiness]);

  // The app in front changes as the user moves around the phone: keep the package hint current.
  useEffect(() => {
    if (kind !== 'android' || !deviceId || targetApp.trim() || isRemote) return;
    let live = true;
    const timer = window.setInterval(() => {
      if (document.hidden) return;
      source.command({ type: 'android_action', serial: deviceId, action: 'foreground_app' }, 'android_action_ack', 5000)
        .then((res) => {
          if (live && 'foreground_app' in res) setForegroundApp(typeof res.foreground_app === 'string' && res.foreground_app ? res.foreground_app : null);
        })
        .catch(() => {});
    }, 5000);
    return () => { live = false; window.clearInterval(timer); };
  }, [source, kind, deviceId, targetApp, isRemote]);

  // Tell the daemon why video fell back (it logs the reason) and show it in the checklist.
  useEffect(() => {
    if (streamNote && !isRemote) void refreshReadiness();
    // Only a new reason triggers this; refreshReadiness reads the latest one through a ref.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [streamNote]);

  // Poll agent activity for the "Agent is using this device" bar and tap ripple.
  // One request at a time, none while the window is hidden, and no reply applied after the pane
  // moved on: a slow answer used to land on top of a newer one.
  useEffect(() => {
    let live = true;
    let inFlight = false;
    const timer = window.setInterval(() => {
      if (inFlight || document.hidden) return;
      inFlight = true;
      source.command({ type: 'device_binding', session_id: chat.id }, 'device_binding', 3000)
        .then((res) => {
          if (!live) return;
          const act = res.activity as AgentActivity | null | undefined;
          setAgentActivity(act ?? null);
          if (act && typeof act.x === 'number' && typeof act.y === 'number') {
            setRipple({ x: act.x, y: act.y });
          }
        })
        .catch(() => {})
        .finally(() => { inFlight = false; });
    }, 800);
    return () => { live = false; window.clearInterval(timer); };
  }, [source, chat.id]);

  // Screenshot fallback loop (used when mode === 'frames').
  useEffect(() => {
    if (!live || !deviceId || mode !== 'frames') return;
    let cancelled = false;
    let frames = 0;
    let lastSec = performance.now();

    const tick = async () => {
      if (cancelled) return;
      const start = performance.now();
      try {
        const res = kind === 'android'
          ? await source.command({ type: 'android_action', serial: deviceId, action: 'screenshot' }, 'android_action_ack', 12000)
          : await source.command({ type: 'ios_action', udid: deviceId, action: 'screenshot' }, 'ios_action_ack', 12000);
        if (!cancelled && typeof res.png_base64 === 'string' && res.png_base64) {
          setFrameSrc(`data:image/png;base64,${res.png_base64}`);
          if (typeof res.width === 'number' && typeof res.height === 'number') {
            setDims({ width: res.width, height: res.height, rotation: Number(res.rotation || 0) });
          }
          setBlackFrame(false);
          setError('');
          frames += 1;
          const now = performance.now();
          if (now - lastSec >= 1000) {
            setFps(Math.round((frames * 1000) / (now - lastSec)));
            frames = 0;
            lastSec = now;
          }
        }
      } catch (e: unknown) {
        if (!cancelled) {
          setError(e instanceof Error ? e.message : 'Screen capture failed');
        }
      }
      if (!cancelled) {
        const elapsed = performance.now() - start;
        const delay = Math.max(180, Math.min(1000, elapsed * 1.2));
        window.setTimeout(tick, delay);
      }
    };

    void tick();
    return () => { cancelled = true; };
  }, [live, deviceId, kind, mode, source]);

  // scrcpy H.264 WebCodecs stream (when mode === 'video').
  useEffect(() => {
    if (!live || !deviceId || mode !== 'video' || kind !== 'android') return;
    const token = typeof window !== 'undefined' ? (new URLSearchParams(window.location.search).get('token') || '') : '';
    const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const wsUrl = `${proto}//${window.location.host}/api/v1/device/stream?serial=${encodeURIComponent(deviceId)}&token=${encodeURIComponent(token)}`;
    let ws: WebSocket | null = null;
    let decoder: VideoDecoder | null = null;
    let closed = false;
    let frames = 0;
    let lastSec = performance.now();
    let failed = false;
    // The first reason wins: a socket that closes after the daemon's fallback message keeps it.
    const failStream = (reason: string) => {
      if (failed) return;
      failed = true;
      setStreamNote(reason);
      setStreamFailed(true);
    };

    try {
      decoder = new VideoDecoder({
        output: (frame) => {
          const canvas = canvasRef.current;
          if (canvas) {
            if (canvas.width !== frame.displayWidth || canvas.height !== frame.displayHeight) {
              canvas.width = frame.displayWidth;
              canvas.height = frame.displayHeight;
              setDims((d) => ({ ...d, width: frame.displayWidth, height: frame.displayHeight }));
            }
            const ctx = canvas.getContext('2d');
            ctx?.drawImage(frame, 0, 0);
          }
          frame.close();
          if (streamNoteRef.current) {
            setStreamNote('');
            setStreamFailed(false);
          }
          frames += 1;
          const now = performance.now();
          if (now - lastSec >= 1000) {
            setFps(Math.round((frames * 1000) / (now - lastSec)));
            frames = 0;
            lastSec = now;
          }
        },
        error: (e) => {
          if (!closed) failStream(`The video decoder stopped: ${e.message}`);
        },
      });
      const nextChunk = createVideoChunker();

      ws = new WebSocket(wsUrl);
      ws.binaryType = 'arraybuffer';
      ws.onmessage = (ev) => {
        if (typeof ev.data === 'string') {
          const reason = streamFallbackReason(ev.data);
          if (reason) failStream(reason);
          return;
        }
        const out = nextChunk(ev.data);
        if (!out || !decoder || decoder.state === 'closed') return;
        try {
          if ('codec' in out) {
            if (out.codec) decoder.configure({ codec: out.codec, optimizeForLatency: true });
            else failStream('The phone sent a video format Noyce cannot read.');
          } else if (decoder.state === 'configured') {
            decoder.decode(new EncodedVideoChunk(out.chunk));
          }
        } catch (e: unknown) {
          if (!closed) failStream(`The video decoder stopped: ${e instanceof Error ? e.message : String(e)}`);
        }
      };
      ws.onerror = () => { if (!closed) failStream('The connection to the video stream failed.'); };
      ws.onclose = (ev) => { if (!closed) failStream(`The video stream closed (code ${ev.code}).`); };
    } catch (e: unknown) {
      failStream(e instanceof Error ? e.message : 'Video could not start.');
    }

    return () => {
      closed = true;
      ws?.close();
      if (decoder && decoder.state !== 'closed') decoder.close();
    };
  }, [live, deviceId, mode, kind]);

  const sendAction = async (payload: Record<string, unknown>): Promise<boolean> => {
    if (!deviceId) return false;
    setError('');
    const interactive = payload.action === 'tap' || payload.action === 'swipe' || payload.action === 'key' || payload.action === 'text';
    const timeoutMs = interactive ? 4000 : 12000;
    try {
      if (kind === 'android') {
        await source.command({ type: 'android_action', serial: deviceId, package: targetApp.trim() || undefined, ...payload }, 'android_action_ack', timeoutMs);
      } else {
        await source.command({ type: 'ios_action', udid: deviceId, bundle_id: targetApp.trim() || undefined, ...payload }, 'ios_action_ack', timeoutMs);
      }
      return true;
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Device action failed');
      return false;
    }
  };

  const launchApp = async () => {
    const app = targetApp.trim();
    if (app && await sendAction({ action: 'launch' })) onToast?.(`Launched ${app}.`);
  };

  const handlePointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (!surfaceRef.current || !deviceId) return;
    const pt = mapSurfacePointer(e.clientX, e.clientY, surfaceRef.current.getBoundingClientRect(), dims.width, dims.height);
    if (pt) dragStartRef.current = pt;
  };

  const handlePointerUp = (e: PointerEvent<HTMLDivElement>) => {
    if (!surfaceRef.current || !deviceId || !dragStartRef.current) return;
    const start = dragStartRef.current;
    dragStartRef.current = null;
    const end = mapSurfacePointer(e.clientX, e.clientY, surfaceRef.current.getBoundingClientRect(), dims.width, dims.height);
    if (!end) return;
    const dist = Math.hypot(end.x - start.x, end.y - start.y);
    if (dist < 14) {
      setRipple(end);
      void sendAction({ action: 'tap', x: end.x, y: end.y, width: dims.width, height: dims.height, rotation: dims.rotation });
    } else {
      void sendAction({ action: 'swipe', x1: start.x, y1: start.y, x2: end.x, y2: end.y, duration_ms: 280 });
    }
  };

  const handleWheel = (e: WheelEvent<HTMLDivElement>) => {
    if (!deviceId) return;
    const cx = Math.round(dims.width / 2);
    const cy = Math.round(dims.height / 2);
    const dy = e.deltaY > 0 ? -320 : 320;
    void sendAction({ action: 'swipe', x1: cx, y1: cy, x2: cx, y2: Math.max(40, Math.min(dims.height - 40, cy + dy)), duration_ms: 200 });
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!deviceId) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      void sendAction({ action: 'key', key: 'enter' });
    } else if (e.key === 'Backspace') {
      e.preventDefault();
      void sendAction({ action: 'key', key: 'delete' });
    } else if (e.key === 'Tab') {
      e.preventDefault();
      void sendAction({ action: 'key', key: 'tab' });
    } else if (e.key === 'Escape') {
      e.preventDefault();
      void sendAction({ action: 'key', key: 'back' });
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      void sendAction({ action: 'text', text: e.key });
    }
  };

  const captureScreenshot = async () => {
    if (!deviceId) return;
    try {
      const res = kind === 'android'
        ? await source.command({ type: 'android_action', serial: deviceId, action: 'screenshot' }, 'android_action_ack', 12000)
        : await source.command({ type: 'ios_action', udid: deviceId, action: 'screenshot' }, 'ios_action_ack', 12000);
      if (typeof res.png_base64 === 'string' && res.png_base64) {
        const dataUrl = `data:image/png;base64,${res.png_base64}`;
        setFrameSrc(dataUrl);
        if (onScreenshot) onScreenshot(dataUrl); else onToast?.('Captured device screenshot.');
      }
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Screenshot failed');
    }
  };

  const openLogs = async () => {
    if (drawer === 'logs') { setDrawer('none'); return; }
    setShowSetup(false);
    setDrawer('logs');
    if (!deviceId) return;
    try {
      const res = kind === 'android'
        ? await source.command({ type: 'android_action', serial: deviceId, package: targetApp.trim() || undefined, action: 'logs' }, 'android_action_ack', 12000)
        : await source.command({ type: 'ios_action', udid: deviceId, bundle_id: targetApp.trim() || undefined, action: 'logs' }, 'ios_action_ack', 12000);
      setLogs(Array.isArray(res.lines) ? (res.lines as string[]) : []);
      setLogsNote(typeof res.note === 'string' ? res.note : '');
      setCrashLine(typeof res.crash_line === 'string' ? res.crash_line : null);
    } catch (e: unknown) {
      setLogs([]);
      setCrashLine(null);
      setLogsNote(e instanceof Error ? e.message : 'Could not read logs.');
    }
  };

  const openTree = async () => {
    if (drawer === 'tree') { setDrawer('none'); return; }
    setShowSetup(false);
    setDrawer('tree');
    if (!deviceId) return;
    try {
      const res = kind === 'android'
        ? await source.command({ type: 'android_action', serial: deviceId, action: 'ui_tree' }, 'android_action_ack', 12000)
        : await source.command({ type: 'ios_action', udid: deviceId, action: 'ui_tree' }, 'ios_action_ack', 12000);
      setUiNodes(Array.isArray(res.nodes) ? (res.nodes as UiNode[]) : []);
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Could not read UI tree');
    }
  };

  const handlePairWifi = async () => {
    setError('');
    try {
      await source.command({ type: 'android_action', action: 'pair', host: pairHost.trim(), code: pairCode.trim() }, 'android_action_ack', 15000);
      if (connectHost.trim()) {
        await source.command({ type: 'android_action', action: 'connect', host: connectHost.trim() }, 'android_action_ack', 15000);
      }
      onToast?.('Wi-Fi device paired.');
      await refreshDevices();
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Wi-Fi pairing failed');
    }
  };

  const cancelQrPairing = useCallback((name: string) => {
    qrRun.current += 1;
    setQr(null);
    setQrStatus('');
    if (name) void source.command({ type: 'android_action', action: 'qr_pair_cancel', name }, 'android_action_ack', 5000).catch(() => {});
  }, [source]);

  // The daemon moves the flow one step per poll; the password lives only in the daemon and the QR code.
  const startQrPairing = async () => {
    setError('');
    const run = ++qrRun.current;
    const steps: Record<string, string> = { waiting: 'Waiting for the phone to scan...', found: 'Pairing...', paired: 'Paired. Connecting...' };
    try {
      const res = await source.command({ type: 'android_action', action: 'qr_pair_start' }, 'android_action_ack', 15000);
      const name = typeof res.name === 'string' ? res.name : '';
      if (run !== qrRun.current) {
        cancelQrPairing(name);
        return;
      }
      setQr({ name, svg: typeof res.svg === 'string' ? res.svg : '' });
      setQrStatus(steps.waiting);
      while (run === qrRun.current) {
        await new Promise((resolve) => window.setTimeout(resolve, 1500));
        if (run !== qrRun.current) return;
        const step = await source.command({ type: 'android_action', action: 'qr_pair_poll', name, op_id: `qr-${name}` }, 'android_action_ack', 20000);
        if (run !== qrRun.current || step.state === 'cancelled') return;
        if (step.state === 'connected') {
          qrRun.current += 1;
          setQr(null);
          setQrStatus('');
          onToast?.('Connected over Wi-Fi.');
          if (typeof step.serial === 'string') {
            setKind('android');
            setDeviceId(step.serial);
          }
          await refreshDevices();
          return;
        }
        setQrStatus(steps[String(step.state)] ?? steps.waiting);
      }
    } catch (e: unknown) {
      if (run !== qrRun.current) return;
      qrRun.current += 1;
      setQr(null);
      setQrStatus('');
      setError(e instanceof Error ? e.message : 'Pairing with a QR code failed');
    }
  };

  // Leaving the pane ends a QR pairing, so its password does not outlive the code on screen.
  useEffect(() => () => {
    if (qrNameRef.current) cancelQrPairing(qrNameRef.current);
  }, [cancelQrPairing]);

  // adb disconnect: the phone stays paired, so next time it only reconnects.
  const disconnectWifi = async (serial: string) => {
    setError('');
    try {
      await source.command({ type: 'android_action', action: 'disconnect', host: serial }, 'android_action_ack', 15000);
      onToast?.(`Disconnected ${serial}. It stays paired, so next time it only needs to reconnect.`);
      setFrameSrc('');
      setDeviceId('');
    } catch (e: unknown) {
      setError(e instanceof Error ? e.message : 'Could not disconnect the device');
    }
  };

  const selectedSim = kind === 'ios' ? iosSims.find((sim) => sim.udid === deviceId) : undefined;
  const bootSimulator = async () => {
    if (!selectedSim) return;
    if (await sendAction({ action: 'boot' })) {
      onToast?.(`Booted ${selectedSim.name}.`);
      await refreshDevices();
    }
  };

  const selectDevice = useCallback((nextKind: DeviceKind, nextId: string) => {
    setKind(nextKind);
    setDeviceId(nextId);
    setFrameSrc('');
    setManualRotation(0);
    setStreamFailed(false);
    setStreamNote('');
    setError('');
  }, []);

  const readinessSummary = summarizeReadiness(readiness);
  const effectiveRotation = (dims.rotation + manualRotation) % 360;
  const landscape = effectiveRotation === 90 || effectiveRotation === 270 || dims.width > dims.height;
  const aspectW = landscape ? Math.max(dims.width, dims.height) : Math.min(dims.width, dims.height);
  const aspectH = landscape ? Math.min(dims.width, dims.height) : Math.max(dims.width, dims.height);
  const aspectRatio = (aspectW / Math.max(1, aspectH)).toFixed(4);
  const problems = readiness.filter((item) => item.state === 'missing' || item.state === 'failed');
  const notes = readiness.filter((item) => item.state === 'fallback');
  const passed = readiness.filter((item) => item.state === 'ok');
  // Once a device is connected and authorized (or a simulator booted), how to connect one is no longer the question.
  const connected = Boolean(deviceId) && readiness.some((item) => (item.id === 'device_authorized' || item.id === 'simulator_booted') && item.state === 'ok');
  const stateWord = (state: ReadinessItem['state']) => ({ ok: 'OK', missing: 'Missing', failed: 'Failed', fallback: 'Fallback' })[state];
  const setupLabel = readinessSummary.pendingCount > 0 ? `Setup (${readinessSummary.pendingCount})` : 'Setup';
  const androidPick = androidDevices.find((d) => d.serial === deviceId);
  const simPick = iosSims.find((sim) => sim.udid === deviceId);
  // The full name, for the tooltip when the toolbar cuts it short.
  const deviceLabel = kind === 'android'
    ? (androidPick ? `${androidPick.model ? `${androidPick.model} · ` : ''}${androidPick.serial} (${androidPick.state})` : '')
    : (simPick ? `${simPick.name} (${simPick.state})` : '');
  const statusTone = !deviceId ? 'offline' : live ? (blackFrame ? 'warn' : 'live') : 'paused';
  const streamTitle = `${live ? 'Pause stream' : 'Resume stream'} (${mode === 'video' ? 'H.264' : 'Frames'}${live ? `, ${fps} fps` : ', paused'})`;

  return (
    <section className="device-pane" aria-label="Device" data-mode={mode}>
      <div className="device-toolbar">
        <div className="device-toolbar-group device-toolbar-target">
          <div className="segmented device-platform" role="tablist" aria-label="Device platform">
            <button type="button" role="tab" className="segment-btn" aria-selected={kind === 'android'} onClick={() => selectDevice('android', androidDevices[0]?.serial || '')}>Android</button>
            <button type="button" role="tab" className="segment-btn" aria-selected={kind === 'ios'} onClick={() => selectDevice('ios', iosSims[0]?.udid || '')}>iOS</button>
          </div>
          <span className="device-status-dot" data-state={statusTone} aria-hidden="true" title={statusTone} />
          {kind === 'android' ? (
            <Select id={`${uid}-dev`} aria-label="Android device" title={deviceLabel || undefined} value={deviceId} onValueChange={(v) => selectDevice('android', v)}>
              {androidDevices.length === 0 && <SelectOption value="">No Android devices</SelectOption>}
              {androidDevices.map((d) => (
                <SelectOption key={d.serial} value={d.serial}>{d.model ? `${d.model} · ` : ''}{d.serial} ({d.state})</SelectOption>
              ))}
            </Select>
          ) : (
            <Select id={`${uid}-sim`} aria-label="iOS Simulator" title={deviceLabel || undefined} value={deviceId} onValueChange={(v) => selectDevice('ios', v)}>
              {iosSims.length === 0 && <SelectOption value="">No simulators</SelectOption>}
              {iosSims.map((s) => (
                <SelectOption key={s.udid} value={s.udid}>{s.name} ({s.state})</SelectOption>
              ))}
            </Select>
          )}
        </div>
        <div className="device-toolbar-group device-toolbar-actions">
          <button
            type="button"
            className="icon-btn"
            aria-label={live ? 'Pause stream' : 'Resume stream'}
            aria-pressed={!live}
            title={streamTitle}
            disabled={!deviceId}
            onClick={() => setLive((v) => !v)}
          >
            <Icon name={live ? 'media-pause' : 'media-play'} size={14} />
          </button>
          <button type="button" className="icon-btn" title="Refresh devices" aria-label="Refresh devices" disabled={loading} onClick={() => { void refreshDevices(); }}>
            <Icon name="refresh" size={14} />
          </button>
          {!isRemote && (
            <button
              type="button"
              className="icon-btn device-setup-btn"
              aria-label={setupLabel}
              title={setupLabel}
              aria-expanded={showSetup}
              onClick={() => {
                setDrawer('none');
                setShowSetup((v) => !v);
              }}
            >
              <Icon name="settings" size={14} />
              {readinessSummary.pendingCount > 0 && <span className="device-setup-dot" aria-hidden="true" />}
            </button>
          )}
          {layoutControl}
          <button type="button" className="icon-btn" title="Close Device pane" aria-label="Close Device pane" onClick={onClose}>
            <Icon name="close" size={14} />
          </button>
        </div>
      </div>

      {/* The app to bind and launch: the desktop refuses both from Remote, so the field is not offered there. */}
      {!isRemote && <div className="device-target-bar">
        <Icon name="package" size={13} />
        <input
          type="text"
          className="device-app-input"
          aria-label={kind === 'android' ? 'App package name' : 'App bundle ID'}
          placeholder={kind === 'android' ? 'Package name' : 'Bundle ID'}
          value={targetApp}
          onChange={(e) => setTargetApp(e.target.value)}
          spellCheck={false}
        />
        {!targetApp.trim() && foregroundApp && kind === 'android' && (
          <button type="button" className="btn sm ghost device-use-fg" onClick={() => setTargetApp(foregroundApp)} title={`Bind foreground app ${foregroundApp}`}>
            Use {foregroundApp}
          </button>
        )}
        {targetApp.trim() && (
          <button type="button" className="icon-btn device-clear-app" aria-label="Clear target app" title="Clear target app" onClick={() => setTargetApp('')}>
            <Icon name="close" size={12} />
          </button>
        )}
        {targetApp.trim() && deviceId && (
          <button type="button" className="btn sm outline device-launch" title={`Open ${targetApp.trim()} on the ${kind === 'android' ? 'device' : 'simulator'}`} onClick={() => { void launchApp(); }}>
            Launch app
          </button>
        )}
      </div>}

      {isRemote && (
        <div className="device-remote-note">
          <SectionHelp doc="devices-and-targets" topic="the Device pane">
            From a phone or browser you can watch this device and take screenshots. To control it, read its logs or connect a device, use Noyce on the computer.
          </SectionHelp>
        </div>
      )}

      {agentActivity && (
        <div className="device-agent-bar" role="status">
          <span className="device-agent-dot" aria-hidden="true" />
          <span className="grow">Agent is using this device: {agentActivity.action}</span>
          {!isRemote && <button
            type="button"
            className="btn sm outline"
            onClick={() => { void source.command({ type: 'device_stop_agent', session_id: chat.id }, 'device_stop_agent_ack', 5000); }}
          >
            Stop agent
          </button>}
        </div>
      )}

      {error && (
        <div className="device-banner-error" role="alert">
          <span>{error}</span>
          {!isRemote && <button type="button" className="btn sm outline" onClick={() => { setDrawer('none'); setShowSetup(true); }}>Fix in Setup</button>}
        </div>
      )}

      <div className="device-body">
        <div className="device-stage">
          {!deviceId ? (
            !looked ? <SkRows n={2} /> : <EmptyState size="fill" icon={<Icon name="phone" size={28} />} title={kind === 'ios' && !iosSupported ? 'iOS Simulator requires macOS' : 'No device connected'}
              reason={kind === 'ios' && !iosSupported ? iosMessage : isRemote ? 'Connect a phone, emulator or simulator to the computer running Noyce.' : 'Plug in an Android phone over USB, pair over Wi-Fi, or boot an emulator / simulator.'}
              action={!isRemote && <button type="button" className="btn outline" onClick={() => { setDrawer('none'); setShowSetup(true); }}>Open setup guide</button>} />
          ) : (
            <div className={`device-mockup ${landscape ? 'landscape' : 'portrait'}`} data-platform={kind}>
              <div className="device-bezel" style={{ '--device-ratio': aspectRatio } as CSSProperties}>
                <div className="device-earpiece" aria-hidden="true" />
                {kind === 'ios' ? (
                  <>
                    <div className="device-hw-btn device-btn-action" aria-hidden="true" />
                    <div className="device-hw-btn device-btn-ios-vol-up" aria-hidden="true" />
                    <div className="device-hw-btn device-btn-ios-vol-down" aria-hidden="true" />
                    <div className="device-hw-btn device-btn-ios-power" aria-hidden="true" />
                  </>
                ) : (
                  <>
                    <div className="device-hw-btn device-btn-vol" aria-hidden="true" />
                    <div className="device-hw-btn device-btn-power" aria-hidden="true" />
                  </>
                )}
                <div
                  ref={surfaceRef}
                  className="device-screen"
                  tabIndex={0}
                  role="application"
                  aria-label="Live device screen"
                  onPointerDown={isRemote ? undefined : handlePointerDown}
                  onPointerUp={isRemote ? undefined : handlePointerUp}
                  onWheel={isRemote ? undefined : handleWheel}
                  onKeyDown={isRemote ? undefined : handleKeyDown}
                >
                  {kind === 'ios' ? (
                    <div className="device-dynamic-island" aria-hidden="true">
                      <span className="device-camera-lens" />
                    </div>
                  ) : (
                    <div className="device-punch-hole" aria-hidden="true">
                      <span className="device-camera-lens" />
                    </div>
                  )}
                  {mode === 'video' ? (
                    <canvas ref={canvasRef} className="device-canvas" />
                  ) : frameSrc ? (
                    <img src={frameSrc} alt="Live device screen" className="device-img" draggable={false} />
                  ) : (
                    <div className="device-screen-placeholder">
                      {live ? 'Waiting for first frame...' : 'Stream paused'}
                    </div>
                  )}
                  {blackFrame && (
                    <div className="device-secure-note">This screen blocks capture; Android shows it black.</div>
                  )}
                  {ripple && (
                    <span
                      className="device-tap-ripple"
                      style={{
                        left: `${(ripple.x / Math.max(1, dims.width)) * 100}%`,
                        top: `${(ripple.y / Math.max(1, dims.height)) * 100}%`,
                      }}
                      onAnimationEnd={() => setRipple(null)}
                    />
                  )}
                </div>
              </div>
            </div>
          )}

          {kind === 'android' && streamFailed && streamNote && !isRemote && (
            <p className="device-stream-note" role="status">
              {streamFallbackNote(streamNote)}{' '}
              <button type="button" className="btn sm outline" onClick={() => { setStreamFailed(false); setStreamNote(''); }}>Try video again</button>
            </p>
          )}

          <div className="device-nav-dock" role="toolbar" aria-label="Device controls">
            {kind === 'android' && !isRemote && (
              <>
                <button type="button" className="icon-btn" aria-label="Back" title="Back" disabled={!deviceId} onClick={() => { void sendAction({ action: 'key', key: 'back' }); }}>
                  <Icon name="back" size={14} />
                </button>
                <button type="button" className="icon-btn" aria-label="Home" title="Home" disabled={!deviceId} onClick={() => { void sendAction({ action: 'key', key: 'home' }); }}>
                  <Icon name="home" size={14} />
                </button>
                <button type="button" className="icon-btn" aria-label="Recents" title="Recents" disabled={!deviceId} onClick={() => { void sendAction({ action: 'key', key: 'recents' }); }}>
                  <Icon name="recents" size={14} />
                </button>
                <button type="button" className="icon-btn" aria-label="Rotate" title="Rotate" aria-pressed={manualRotation !== 0} disabled={!deviceId} onClick={() => setManualRotation((r) => (r + 90) % 180)}>
                  <Icon name="rotate" size={14} />
                </button>
                <span className="device-dock-sep" aria-hidden="true" />
              </>
            )}
            <button type="button" className="icon-btn" aria-label="Screenshot" title="Screenshot" disabled={!deviceId} onClick={() => { void captureScreenshot(); }}>
              <Icon name="camera" size={14} />
            </button>
            {!isRemote && (
              <>
                <button type="button" className="icon-btn" aria-label="Logs" title="Logs" disabled={!deviceId} aria-pressed={drawer === 'logs'} onClick={() => { void openLogs(); }}>
                  <Icon name="terminal" size={14} />
                </button>
                <button type="button" className="icon-btn" aria-label="UI tree" title="UI tree" disabled={!deviceId} aria-pressed={drawer === 'tree'} onClick={() => { void openTree(); }}>
                  <Icon name="layers" size={14} />
                </button>
              </>
            )}
          </div>
        </div>

        {showSetup && !isRemote && (
          <aside className="device-drawer" aria-label="Device setup and readiness">
            <div className="device-drawer-head">
              <strong>Device setup</strong>
              <button type="button" className="icon-btn" aria-label="Close setup" onClick={() => setShowSetup(false)}>
                <Icon name="close" size={14} />
              </button>
            </div>
            {readiness.length > 0 && problems.length === 0 && <p className="device-check-fix">Ready. Nothing needs your attention.</p>}
            {[...problems, ...notes].length > 0 && (
              <ul className="device-checklist">
                {[...problems, ...notes].map((item) => (
                  <li key={item.id} className={`device-check-${item.state}`}>
                    <span className="device-check-badge">{stateWord(item.state)}</span>
                    <div className="device-check-body">
                      <div className="device-check-label">{item.label}</div>
                      {item.fix && <div className="device-check-fix">{item.fix}</div>}
                      {item.id === 'stream_ok' && streamNote && <div className="device-check-fix">Reason: {streamNote}</div>}
                      {item.id === 'simulator_booted' && selectedSim && (
                        <button type="button" className="btn sm outline" onClick={() => { void bootSimulator(); }}>Boot {selectedSim.name}</button>
                      )}
                      {item.id === 'target_installed' && (
                        <input
                          type="text"
                          className="device-app-input"
                          aria-label={kind === 'android' ? 'Package name to test' : 'Bundle ID to test'}
                          placeholder={kind === 'android' ? 'com.yourcompany.app' : 'com.yourcompany.ios'}
                          value={targetApp}
                          onChange={(e) => setTargetApp(e.target.value)}
                          spellCheck={false}
                        />
                      )}
                    </div>
                  </li>
                ))}
              </ul>
            )}
            {passed.length > 0 && (
              <details className="device-passed">
                <summary>{passed.length} {passed.length === 1 ? 'check' : 'checks'} passed</summary>
                <ul className="device-checklist">
                  {passed.map((item) => (
                    <li key={item.id} className="device-check-ok">
                      <span className="device-check-badge icon-badge" title="OK"><Icon name="check" size={13} /><span className="sr-only">OK</span></span>
                      <div className="device-check-body"><div className="device-check-label">{item.label}</div></div>
                    </li>
                  ))}
                </ul>
              </details>
            )}
            {kind === 'android' && androidPick?.wireless && (
              <div className="device-wifi-row">
                <span className="grow">Connected over Wi-Fi as <code>{androidPick.serial}</code></span>
                <button type="button" className="btn sm outline" title="Disconnect this device. It stays paired, so next time it only needs to reconnect." onClick={() => { void disconnectWifi(androidPick.serial); }}>Disconnect</button>
              </div>
            )}
            <details className="device-connect" open={!connected}>
              <summary>{connected ? 'Connect another device' : 'Connect a device'}</summary>
            {kind === 'android' ? (
              <div className="device-wizard">
                <div className="dev-tabs" role="tablist" aria-label="Connection method">
                  <button type="button" role="tab" className="dev-tab" aria-selected={setupMode === 'usb'} onClick={() => setSetupMode('usb')}>USB</button>
                  <button type="button" role="tab" className="dev-tab" aria-selected={setupMode === 'wifi'} onClick={() => setSetupMode('wifi')}>Wi-Fi</button>
                </div>
                {setupMode === 'usb' ? (
                  <ol className="device-steps">
                    <li>Install <a href="https://developer.android.com/tools/releases/platform-tools" target="_blank" rel="noreferrer">Android SDK Platform-Tools</a>. Noyce finds <code>adb</code> on PATH or in the Android SDK folder (<code>ANDROID_HOME</code>).</li>
                    <li>On your phone: Settings &gt; About phone &gt; tap <strong>Build number</strong> 7 times.</li>
                    <li>Settings &gt; Developer options &gt; turn on <strong>USB debugging</strong>, plug in USB, and tap <strong>Allow</strong>.</li>
                  </ol>
                ) : (
                  <div className="device-wifi-form">
                    <div className="dev-tabs" role="tablist" aria-label="Wi-Fi pairing method">
                      <button type="button" role="tab" className="dev-tab" aria-selected={wifiMethod === 'qr'} onClick={() => setWifiMethod('qr')}>QR code</button>
                      <button type="button" role="tab" className="dev-tab" aria-selected={wifiMethod === 'code'} onClick={() => { cancelQrPairing(qr?.name ?? ''); setWifiMethod('code'); }}>Pairing code</button>
                    </div>
                    {wifiMethod === 'qr' ? (
                      qr ? (
                        <div className="device-qr">
                          <img src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(qr.svg)}`} alt="QR code to scan with Pair device with QR code on the phone" width={180} height={180} />
                          <p className="device-check-fix">On the phone: Developer options &gt; Wireless debugging &gt; Pair device with QR code, then scan this code. The phone and this computer must be on the same Wi-Fi.</p>
                          <p role="status" className="device-qr-status">{qrStatus}</p>
                          <button type="button" className="btn sm outline" onClick={() => cancelQrPairing(qr.name)}>Cancel</button>
                        </div>
                      ) : (
                        <>
                          <p className="device-check-fix">Show a code here, then scan it from Developer options &gt; Wireless debugging &gt; Pair device with QR code. If it cannot find the phone, use Pairing code.</p>
                          <button type="button" className="btn sm" onClick={() => { void startQrPairing(); }}>Show QR code</button>
                        </>
                      )
                    ) : (
                      <>
                        <p className="device-check-fix">Developer options &gt; Wireless debugging &gt; Pair device with pairing code:</p>
                        <input type="text" aria-label="Pairing address" placeholder="IP:pairing-port (e.g. 192.168.1.42:37123)" value={pairHost} onChange={(e) => setPairHost(e.target.value)} />
                        <input type="text" inputMode="numeric" aria-label="Pairing code" placeholder="6-digit pairing code" value={pairCode} onChange={(e) => setPairCode(e.target.value)} />
                        <input type="text" aria-label="Connect address" placeholder="Connect IP:port (from Wireless debugging)" value={connectHost} onChange={(e) => setConnectHost(e.target.value)} />
                        <button type="button" className="btn sm" disabled={!pairHost.trim() || !pairCode.trim()} onClick={() => { void handlePairWifi(); }}>Pair and connect</button>
                      </>
                    )}
                  </div>
                )}
              </div>
            ) : (
              <div className="device-wizard">
                <ol className="device-steps">
                  <li>Install Xcode and run <code>xcode-select --install</code>.</li>
                  <li>Boot a simulator: pick one above and select Boot in the checklist, or open Simulator from Xcode.</li>
                  <li>For touch and UI tree: <code>brew install facebook/fb/idb-companion &amp;&amp; pip install fb-idb</code>.</li>
                </ol>
              </div>
            )}
            </details>
            <SectionHelp doc="devices-and-targets" topic="the Device pane">
              Watch and control an Android phone, emulator or iOS Simulator, and let this chat's agent test on it.
            </SectionHelp>
          </aside>
        )}

        {drawer === 'logs' && (
          <aside className="device-drawer" aria-label="Device logs">
            <div className="device-drawer-head">
              <strong>Logs</strong>
              <button type="button" className="icon-btn" aria-label="Close logs" onClick={() => setDrawer('none')}>
                <Icon name="close" size={14} />
              </button>
            </div>
            {logsNote && <div className="device-check-fix">{logsNote}</div>}
            {crashLine && <div className="device-crash-banner">Crash detected: {crashLine}</div>}
            <pre className="device-pre">{logs.length > 0 ? logs.join('\n') : 'No log lines.'}</pre>
          </aside>
        )}

        {drawer === 'tree' && (
          <aside className="device-drawer" aria-label="Device UI tree">
            <div className="device-drawer-head">
              <strong>UI tree ({uiNodes.length})</strong>
              <button type="button" className="icon-btn" aria-label="Close UI tree" onClick={() => setDrawer('none')}>
                <Icon name="close" size={14} />
              </button>
            </div>
            <pre className="device-pre">{uiNodes.length > 0 ? JSON.stringify(uiNodes, null, 2) : 'Empty UI tree.'}</pre>
          </aside>
        )}
      </div>
    </section>
  );
}
