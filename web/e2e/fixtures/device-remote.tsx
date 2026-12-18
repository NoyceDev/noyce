// The Device pane as a phone or browser sees it over Remote: an account source whose desktop
// answers like the daemon's remote_device_refusal (list, readiness, binding and screenshots only).
import { createRoot } from 'react-dom/client';
import { DevicePane } from '../../app-ui/ui/DevicePane';
import type { Chat, Source } from '../../app-ui/data/source';

const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
const scenario = new URLSearchParams(location.search).get('scenario') || 'device';
// Commands the desktop would refuse; the pane must never send one.
const refused: string[] = [];
(window as unknown as { refused: string[] }).refused = refused;

function allowed(request: Record<string, unknown>): boolean {
  const type = String(request.type);
  if (['android_devices', 'ios_simulators', 'device_binding', 'device_readiness'].includes(type)) return true;
  return (type === 'android_action' || type === 'ios_action') && request.action === 'screenshot';
}

const source = {
  kind: 'account',
  async command(request: Record<string, unknown>) {
    if (!allowed(request)) {
      refused.push(`${request.type}:${request.action ?? ''}`);
      throw new Error('Remote devices can view the device screen only. Use Noyce on the computer to control it.');
    }
    switch (request.type) {
      case 'android_devices':
        return scenario === 'none'
          ? { type: 'android_devices', devices: [], default_serial: null }
          : { type: 'android_devices', devices: [{ serial: 'emulator-5554', state: 'device', kind: 'emulator', model: 'Pixel 7' }], default_serial: 'emulator-5554' };
      case 'ios_simulators':
        return { type: 'ios_simulators', supported: true, simulators: [] };
      case 'device_readiness':
        return { type: 'device_readiness', items: [{ id: 'adb_found', label: 'ADB installed', state: 'ok' }] };
      case 'device_binding':
        return { type: 'device_binding', activity: null };
      default:
        if (scenario === 'error') throw new Error('Screen capture failed: device went away');
        return { type: 'android_action_ack', action: 'screenshot', png_base64: PNG, width: 1080, height: 1920, rotation: 0 };
    }
  },
} as unknown as Source;

const chat = { id: 'chat-remote', title: 'Device on Remote', agent: 'claude-code', project: 'noyce', state: 'idle', lastAt: '2026-12-18T00:00:00.000Z', subagents: [] } as unknown as Chat;

createRoot(document.getElementById('fixture')!).render(
  <div style={{ height: '100vh', display: 'flex' }}>
    <DevicePane source={source} chat={chat} onClose={() => undefined} layoutControl={null} />
  </div>,
);
