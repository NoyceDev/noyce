// Settings > Appearance: light or dark, contrast and text size, then the colours of each theme.
import { useId, useState, type CSSProperties } from 'react';
import { applyContrast, applyLook, applyTextSize, applyThemeMode, lookColors, lookFields, NOYCE_COLORS, readContrast, readLook, readTextSize, readThemeMode, TEXT_SIZES, type Contrast, type Look, type Side, type ThemeMode } from '../../lib/theme';
import { usePluginContributions, type PluginThemeEntry } from '../data/plugins';
import type { Source } from '../data/source';
import { Icon } from '../ui/Icon';
import { usePref } from '../ui/prefs';
import { Select, SelectOption } from '../ui/Select';
import { Group, Row, Segmented, Switch } from './Settings';

/** Offered in the colour picker next to any colour of the person's own. */
const ACCENTS = ['#c9f24b', '#8cb518', '#bdaee0', '#a78bfa', '#f472b6', '#f87171', '#facc15', '#4ade80', '#2dd4bf', '#38bdf8'];

/** A colour as a swatch that opens the picker and its hex value to type or paste. */
function ColorField({ label, value, disabled, onChange }: { label: string; value: string; disabled?: boolean; onChange: (hex: string) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  const list = useId();
  return (
    <span className="color-field" data-off={disabled || undefined}>
      <input className="control-color" type="color" aria-label={`Pick the ${label}`} value={value} disabled={disabled} list={list} onChange={(e) => { setTyped(null); onChange(e.target.value); }} />
      <datalist id={list}>{ACCENTS.map((hex) => <option key={hex} value={hex} />)}</datalist>
      <span aria-hidden="true">#</span>
      <input type="text" aria-label={`${label}, hex value`} value={typed ?? value.slice(1).toUpperCase()} disabled={disabled} spellCheck={false} autoComplete="off" autoCapitalize="characters"
        onChange={(e) => {
          const text = e.target.value.replace(/[^0-9a-f]/gi, '').slice(0, 6);
          setTyped(text);
          if (text.length === 6) onChange(`#${text.toLowerCase()}`);
        }}
        onBlur={() => setTyped(null)} />
    </span>
  );
}

/** A few lines of code and a button in a theme's own colours, whichever theme is on screen. */
function CodePreview({ look, side }: { look: Look; side: Side }) {
  const colors = { ...NOYCE_COLORS[side], ...lookColors(look, side) };
  const style = Object.fromEntries(Object.entries(colors).map(([token, value]) => [`--${token}`, value])) as CSSProperties;
  return (
    <details className="look-code">
      <summary><span>Code preview</span><Icon name="chevronRight" size={14} /></summary>
      <div className="look-preview" data-look={side} style={style} aria-hidden="true">
        <pre>
          <span className="tk-c">{'// Say hello once'}</span>{'\n'}
          <span className="tk-k">export function</span> <span className="tk-f">greet</span>(name: <span className="tk-t">string</span>) {'{'}{'\n'}
          <del>{'  '}<span className="tk-k">return</span> <span className="tk-s">{"'Hello'"}</span>;</del>{'\n'}
          <ins>{'  '}<span className="tk-k">return</span> <span className="tk-s">{'`Hello, ${name}`'}</span>;</ins>{'\n'}
          {'}'}
        </pre>
        <div><span className="btn primary">Send</span><span className="look-selected">Selected chat</span><span className="look-link">Link</span></div>
      </div>
    </details>
  );
}

function LookCard({ side, themes, high }: { side: Side; themes: PluginThemeEntry[]; high: boolean }) {
  const [look, setLook] = useState<Look>(() => readLook(side));
  const name = side === 'light' ? 'Light' : 'Dark';
  const change = (next: Look) => { applyLook(side, next); setLook(readLook(side)); };
  const base = lookFields({ preset: look.preset }, side);
  const shown = lookFields(look, side);
  const own = Boolean(look.background || look.foreground || look.accent);
  // The chosen preset stays listed while the plugins are still being read.
  const presets = [...themes.filter((t) => t[side]), ...(look.preset && !themes.some((t) => t.key === look.preset?.key) ? [look.preset] : [])];
  const field = (part: 'background' | 'foreground' | 'accent', title: string, desc?: string) => (
    <Row title={title} desc={desc}>
      <ColorField label={`${name} theme ${part}`} value={shown[part]} disabled={high && part !== 'accent'} onChange={(hex) => change({ ...look, [part]: hex === base[part] ? undefined : hex })} />
    </Row>
  );
  return (
    <Group title={`${name} theme`}>
      <Row title="Preset">
        <span className="look-preset">
          {own && <button type="button" className="icon-btn" aria-label={`Reset the ${name} theme colors`} title="Reset colors" onClick={() => change({ preset: look.preset })}><Icon name="undo" /></button>}
          <Select aria-label={`${name} theme preset`} value={look.preset?.key ?? ''} disabled={high} onValueChange={(key) => { const preset = presets.find((t) => t.key === key); change(preset ? { preset } : {}); }}>
            <SelectOption value="">{`Default ${name}`}</SelectOption>
            {presets.map((t) => <SelectOption key={t.key} value={t.key}>{t.label}</SelectOption>)}
          </Select>
        </span>
      </Row>
      {field('background', 'Background', 'Noyce adjusts the colors you pick so text stays readable.')}
      {field('foreground', 'Foreground')}
      {field('accent', 'Accent')}
      <CodePreview look={look} side={side} />
    </Group>
  );
}

function PluginLooks({ source, high }: { source: Source; high: boolean }) {
  const { themes } = usePluginContributions(source);
  return <><LookCard side="light" themes={themes} high={high} /><LookCard side="dark" themes={themes} high={high} /></>;
}

export function Appearance({ source }: { source: Source }) {
  const [mode, setMode] = useState<ThemeMode>(readThemeMode);
  const [contrast, setContrast] = useState<Contrast>(readContrast);
  const [size, setSize] = useState(readTextSize);
  const [showTemp, setShowTemp] = usePref('show-temp-folders', false);
  const [showArchived, setShowArchived] = usePref('show-archived-projects', false);
  const [media, setMedia] = usePref('media-controls', true);
  return (
    <>
      <Group title="Appearance">
        <Row title="Theme">
          <Segmented label="Theme" value={mode} options={[['system', 'System', 'monitor'], ['light', 'Light', 'sun'], ['dark', 'Dark', 'moon']]} onChange={(m) => { setMode(m); applyThemeMode(m); }} />
        </Row>
        <Row title="Contrast" desc="High uses pure black or white, stronger borders and brighter text, and keeps only your accent.">
          <Segmented label="Contrast" value={contrast} options={[['standard', 'Default'], ['high', 'High']]} onChange={(c) => { setContrast(c); applyContrast(c); }} />
        </Row>
        <Row title="Font size">
          <Select aria-label="Font size" value={size} onValueChange={(v) => { setSize(v); applyTextSize(v); }}>
            {TEXT_SIZES.map(([value, label]) => <SelectOption key={value} value={value}>{label}</SelectOption>)}
          </Select>
        </Row>
      </Group>
      <PluginLooks source={source} high={contrast === 'high'} />
      <Group title="Sidebar">
        <Row title="Show scratch, temp and agent folders" desc="Off keeps the sidebar to your projects. You can also change this from the filter menu.">
          <Switch label="Show scratch, temp and agent folders" on={showTemp} onChange={setShowTemp} />
        </Row>
        <Row title="Show archived projects">
          <Switch label="Show archived projects" on={showArchived} onChange={setShowArchived} />
        </Row>
      </Group>
      {source.kind !== 'account' && <Group title="Status bar">
        <Row title="Show what is playing" desc="Song, artist and play controls from your computer's media controls, when something is playing. Nothing is saved or sent anywhere.">
          <Switch label="Show what is playing" on={media} onChange={setMedia} />
        </Row>
      </Group>}
    </>
  );
}
