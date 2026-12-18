import { Icon } from '../ui/Icon';

/**
 * The Overview's one Device row. It opens the Device pane (DevicePane.tsx), which lists Android
 * devices and iOS Simulators and holds their logs, layout, setup and app launch.
 */
export function DeviceSection({ onOpenDevice, deviceOpen = false }: { onOpenDevice: () => void; deviceOpen?: boolean }) {
  return (
    <button type="button" className="ov-row" aria-pressed={deviceOpen} title="Opens the Device pane: watch and control an Android phone, emulator or iOS Simulator" onClick={onOpenDevice}>
      <Icon name="phone" /><span className="grow">Device</span>
      <span className="meta">{deviceOpen ? 'Open' : 'Phone / Simulator'}</span>
      <Icon name="forward" size={14} />
    </button>
  );
}
