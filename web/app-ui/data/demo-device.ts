// The website demo's Device pane: a made-up Android emulator running a made-up notes app
// (com.example.notes), answering in the shapes the desktop's device commands use. Its screens are
// drawn on a canvas in the browser, so the demo loads nothing. Sending a message in the device
// chat plays one agent turn that drives the app through noyce_device, step by step.
import type { Message } from './source';

const W = 540;
const H = 1170;
const SERIAL = 'emulator-5554';
const PACKAGE = 'com.example.notes';
const EMAIL = 'demo@example.com';

type Screen = 'welcome' | 'form' | 'email' | 'password' | 'signed-in';

const INK = '#1c2321';
const MUTED = '#5f6b67';
const ACCENT = '#2f6b5a';
const PAPER = '#f6f4ef';

function roundRect(g: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number, fill: string, stroke?: string) {
  g.beginPath();
  g.roundRect(x, y, w, h, r);
  g.fillStyle = fill;
  g.fill();
  if (stroke) { g.lineWidth = 3; g.strokeStyle = stroke; g.stroke(); }
}

function text(g: CanvasRenderingContext2D, s: string, x: number, y: number, size: number, color: string, weight = 400, align: CanvasTextAlign = 'left') {
  g.font = `${weight} ${size}px system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`;
  g.fillStyle = color;
  g.textAlign = align;
  g.fillText(s, x, y);
}

function field(g: CanvasRenderingContext2D, y: number, label: string, value: string, focused: boolean) {
  text(g, label, 48, y - 16, 24, MUTED, 500);
  roundRect(g, 44, y, W - 88, 84, 16, '#ffffff', focused ? ACCENT : '#d6d2c8');
  if (value) text(g, value, 72, y + 54, 30, INK);
  if (focused) { g.fillStyle = ACCENT; g.fillRect(value ? 72 + g.measureText(value).width + 4 : 72, y + 22, 3, 42); }
}

function button(g: CanvasRenderingContext2D, y: number, label: string, primary = true) {
  roundRect(g, 44, y, W - 88, 92, 46, primary ? ACCENT : 'transparent', primary ? undefined : ACCENT);
  text(g, label, W / 2, y + 58, 32, primary ? '#ffffff' : ACCENT, 600, 'center');
}

function draw(screen: Screen): string {
  const canvas = document.createElement('canvas');
  canvas.width = W;
  canvas.height = H;
  const g = canvas.getContext('2d');
  if (!g) return '';
  g.fillStyle = PAPER;
  g.fillRect(0, 0, W, H);
  // Status bar.
  text(g, '9:41', 36, 46, 24, INK, 600);
  roundRect(g, W - 88, 30, 48, 20, 5, INK);
  if (screen === 'welcome') {
    roundRect(g, W / 2 - 70, 300, 140, 140, 36, ACCENT);
    for (let i = 0; i < 3; i++) roundRect(g, W / 2 - 38, 336 + i * 26, i === 2 ? 46 : 76, 12, 6, '#ffffff');
    text(g, 'Notes', W / 2, 530, 64, INK, 700, 'center');
    text(g, 'Your notes on every device', W / 2, 584, 28, MUTED, 400, 'center');
    button(g, 880, 'Sign in');
    button(g, 996, 'Create account', false);
  } else if (screen === 'signed-in') {
    text(g, 'Notes', 44, 150, 56, INK, 700);
    roundRect(g, 44, 190, W - 88, 70, 16, '#dcebe4');
    text(g, `Signed in as ${EMAIL}`, 66, 234, 22, ACCENT, 600);
    const notes: [string, string][] = [['Grocery list', 'Oats, lemons, coffee'], ['Trip ideas', 'Coast road, two nights'], ['Meeting notes', 'Ship the beta on Friday']];
    notes.forEach(([title, line], i) => {
      const y = 300 + i * 150;
      roundRect(g, 44, y, W - 88, 128, 20, '#ffffff', '#e4e0d6');
      text(g, title, 72, y + 54, 32, INK, 600);
      text(g, line, 72, y + 96, 24, MUTED);
    });
    roundRect(g, W - 148, H - 200, 104, 104, 52, ACCENT);
    text(g, '+', W - 96, H - 124, 60, '#ffffff', 400, 'center');
  } else {
    text(g, 'Sign in', 44, 190, 56, INK, 700);
    text(g, 'Welcome back to Notes.', 44, 244, 28, MUTED);
    field(g, 360, 'Email', screen === 'form' ? '' : EMAIL, screen === 'email');
    field(g, 520, 'Password', screen === 'password' ? '\u2022'.repeat(8) : '', screen === 'password');
    button(g, 700, 'Continue');
  }
  return canvas.toDataURL('image/png').replace(/^data:image\/png;base64,/, '');
}

const node = (id: string, label: string, y: number, h: number, clickable = true) =>
  ({ id: `${PACKAGE}:id/${id}`, class: clickable ? 'android.widget.Button' : 'android.widget.TextView', text: label, bounds: [88, y * 2, (W - 44) * 2, (y + h) * 2] as [number, number, number, number], clickable });
const FORM = [node('title', 'Sign in', 130, 70, false), node('email', 'Email', 360, 84), node('password', 'Password', 520, 84), node('continue', 'Continue', 700, 92)];
const TREE: Record<Screen, ReturnType<typeof node>[]> = {
  welcome: [node('title', 'Notes', 470, 70, false), node('sign_in', 'Sign in', 880, 92), node('create_account', 'Create account', 996, 92)],
  form: FORM, email: FORM, password: FORM,
  'signed-in': [node('title', 'Notes', 100, 60, false), node('note_0', 'Grocery list', 300, 128), node('note_1', 'Trip ideas', 450, 128), node('note_2', 'Meeting notes', 600, 128)],
};
const LOGS = [
  'I ActivityManager: Displayed com.example.notes/.MainActivity: +412ms',
  'I NotesApp: SignInScreen shown',
  'I NotesApp: sign-in request sent',
  'I NotesApp: signed in, 3 notes loaded',
];

/** The agent's turn: each tool step, the screen it leaves behind, and the device action it shows. */
const TURN: { at: number; step: string; action: string; screen?: Screen }[] = [
  { at: 500, step: 'ui_tree', action: 'ui_tree' },
  { at: 2000, step: 'tap_element text="Sign in"', action: 'tap_element', screen: 'form' },
  { at: 3600, step: `text "${EMAIL}"`, action: 'text', screen: 'email' },
  { at: 5200, step: 'text (password, not echoed)', action: 'text', screen: 'password' },
  { at: 6800, step: 'tap_element text="Continue"', action: 'tap_element', screen: 'signed-in' },
  { at: 8400, step: 'screenshot', action: 'screenshot' },
  { at: 9700, step: `crash_check package=${PACKAGE}`, action: 'crash_check' },
];
const REPLY_AT = 11300;
const REPLY = 'Sign-in works on the emulator. **Sign in** opens the form, the email and password go in, and **Continue** lands on the notes list. No crash in the app\'s logs.';

/** Seed history for the device chat. */
export const DEMO_DEVICE_MESSAGES = (at: (min: number) => string): Message[] => [
  { id: 'd1', role: 'user', text: 'Add email sign-in to the notes app.', tool: null, at: at(40) },
  { id: 'd2', role: 'tool', text: 'src/screens/SignIn.tsx', tool: 'Edit', at: at(38) },
  { id: 'd3', role: 'tool', text: 'npx expo run:android', tool: 'Bash', at: at(35) },
  { id: 'd4', role: 'assistant', text: 'Email sign-in is in: a **Sign in** screen with email and password, and the notes list after it. The debug build is installed on the emulator.', tool: null, at: at(34) },
];

export class DemoDevice {
  private screen: Screen = 'welcome';
  private frames = new Map<Screen, string>();
  /** The action the agent is running; it stays shown for the whole turn so the pane does not jump. */
  private activity: string | null = null;
  private running = false;

  private frame(): string {
    let png = this.frames.get(this.screen);
    if (png === undefined) { png = draw(this.screen); this.frames.set(this.screen, png); }
    return png;
  }

  /** Answers the Device pane's commands, or null for anything that is not a device command. */
  command(request: Record<string, unknown>): Record<string, unknown> | null {
    switch (request.type) {
      case 'android_devices': return { devices: [{ serial: SERIAL, state: 'device', kind: 'emulator', model: 'Pixel 8' }], default_serial: SERIAL };
      case 'ios_simulators': return { supported: true, simulators: [] };
      case 'device_readiness': return { items: [
        { id: 'adb_found', label: 'ADB installed', state: 'ok' },
        { id: 'device_authorized', label: 'Device connected and authorized', state: 'ok' },
      ], foreground_app: PACKAGE };
      case 'device_bind':
      case 'device_binding': {
        return { activity: this.activity ? { action: this.activity } : null };
      }
      case 'device_stop_agent': return {};
      case 'android_action': {
        if (request.action === 'screenshot') return { action: 'screenshot', png_base64: this.frame(), width: W * 2, height: H * 2, rotation: 0 };
        if (request.action === 'ui_tree') { const nodes = TREE[this.screen]; return { action: 'ui_tree', nodes, count: nodes.length }; }
        if (request.action === 'logs') return { action: 'logs', lines: LOGS };
        return null;
      }
      default: return null;
    }
  }

  /** Plays the agent's turn into `list`, calling `changed` after each new message and `done` at the end. */
  play(list: Message[], changed: () => void, done: () => void): boolean {
    if (this.running) return false;
    this.running = true;
    this.screen = 'welcome';
    const start = Date.now();
    for (const s of TURN) {
      setTimeout(() => {
        list.push({ id: `dt${start}-${s.at}`, role: 'tool', text: s.step, tool: 'noyce_device', at: new Date().toISOString() });
        this.activity = s.action;
        changed();
        if (s.screen) { const next = s.screen; setTimeout(() => { this.screen = next; }, 700); }
      }, s.at);
    }
    setTimeout(() => {
      list.push({ id: `dr${start}`, role: 'assistant', text: REPLY, tool: null, at: new Date().toISOString() });
      this.running = false;
      this.activity = null;
      changed();
      done();
    }, REPLY_AT);
    return true;
  }
}
