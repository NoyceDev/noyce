import test from 'node:test';
import assert from 'node:assert/strict';
import { pickActiveHost, parseHostCapabilities, hostSwitchRows } from '../app-ui/data/host-selection.ts';

test('pickActiveHost prefers explicit selected host when remoteEnabled', () => {
  const hosts = [
    { id: 'h1', name: 'Work Mac', lastSeenAt: '2026-12-02T00:00:00Z', online: true, remoteEnabled: true },
    { id: 'h2', name: 'Home PC', lastSeenAt: '2026-12-01T00:00:00Z', online: false, remoteEnabled: true },
  ];
  assert.equal(pickActiveHost(hosts, 'h2', true)?.id, 'h2');
  assert.equal(pickActiveHost(hosts, 'h2')?.id, 'h1');
  assert.equal(pickActiveHost(hosts, 'missing')?.id, 'h1');
  assert.equal(pickActiveHost([{ ...hosts[0], remoteEnabled: false }], 'h1'), null);
});

test('parseHostCapabilities extracts platform and boolean feature flags', () => {
  const caps = parseHostCapabilities({
    type: 'host_capabilities',
    platform: 'macos',
    arch: 'aarch64',
    features: { files: true, diffs: true, approvals: true, ios_simulators: true },
  });
  assert.equal(caps?.platform, 'macos');
  assert.equal(caps?.arch, 'aarch64');
  assert.equal(caps?.features.ios_simulators, true);
  assert.equal(parseHostCapabilities({ type: 'error' }), null);
});

test('a remembered desktop that is away does not block one that is online', () => {
  const laptop = { id: 'laptop', name: 'Laptop', lastSeenAt: '2026-12-01T00:00:00Z', online: false, remoteEnabled: true };
  const desk = { id: 'desk', name: 'Workstation', lastSeenAt: '2026-12-02T00:00:00Z', online: true, remoteEnabled: true };
  assert.equal(pickActiveHost([desk, laptop], 'laptop')?.id, 'desk');
  // With nothing online, the remembered desktop is still the one to wait for.
  assert.equal(pickActiveHost([{ ...desk, online: false }, laptop], 'laptop')?.id, 'laptop');
  // A desktop with Remote off is never picked, even when it is the only one online.
  assert.equal(pickActiveHost([{ ...desk, remoteEnabled: false }, laptop], 'laptop')?.id, 'laptop');
  // Unless it is the one in use: an open chat never changes computer by itself.
  assert.equal(pickActiveHost([desk, { ...laptop, remoteEnabled: false }], 'laptop', true)?.id, 'laptop');
});

test('the phone sheet lists every paired desktop so switching is one tap', () => {
  const hosts = [
    { id: 'desk', name: 'Workstation', lastSeenAt: '', online: true, remoteEnabled: true },
    { id: 'laptop', name: 'Laptop', lastSeenAt: '', online: false, remoteEnabled: true },
    { id: 'old', name: 'Old PC', lastSeenAt: '', online: true, remoteEnabled: false },
  ];
  assert.deepEqual(hostSwitchRows(hosts, 'desk', 'ready'), [
    { id: 'desk', name: 'Workstation', status: 'Connected', current: true, disabled: false },
    { id: 'laptop', name: 'Laptop', status: 'Offline', current: false, disabled: false },
    { id: 'old', name: 'Old PC', status: 'Remote is off', current: false, disabled: true },
  ]);
  assert.equal(hostSwitchRows(hosts, 'desk', 'finding')[0].status, 'Connecting');
  // One computer needs no switcher: the sheet shows the single computer row instead.
  assert.deepEqual(hostSwitchRows(hosts.slice(0, 1), 'desk', 'ready'), []);
});
