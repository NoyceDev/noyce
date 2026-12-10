import { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Select, SelectOption } from '../../app-ui/ui/Select';

const many = Array.from({ length: 60 }, (_, i) => `Option ${String(i + 1).padStart(2, '0')}`);
const long = 'A very long option label that keeps going well past any sensible column width to prove it is clipped and not overflowing';

function Fixture() {
  const [fruit, setFruit] = useState('apple');
  const [big, setBig] = useState('Option 01');
  const [edge, setEdge] = useState('Option 55');
  const [wide, setWide] = useState('long');
  const [log, setLog] = useState<string[]>([]);
  const note = (name: string, v: string) => setLog((l) => [...l, `${name}:${v}`]);
  return <div style={{ padding: 16, display: 'grid', gap: 12, width: 'min(320px, 100%)' }}>
    <Select aria-label="Fruit" value={fruit} onValueChange={(v) => { setFruit(v); note('fruit', v); }}>
      <SelectOption value="apple">Apple</SelectOption>
      <SelectOption value="banana">Banana</SelectOption>
      <SelectOption value="blueberry" disabled>Blueberry</SelectOption>
      <SelectOption value="cherry">Cherry</SelectOption>
    </Select>
    <Select aria-label="Disabled" value="a" disabled onValueChange={(v) => note('disabled', v)}><SelectOption value="a">Locked</SelectOption></Select>
    <Select aria-label="Empty" value="" onValueChange={(v) => note('empty', v)}>{[]}</Select>
    <Select aria-label="Many" value={big} onValueChange={(v) => { setBig(v); note('many', v); }}>
      {many.map((m) => <SelectOption key={m} value={m}>{m}</SelectOption>)}
    </Select>
    <Select aria-label="Long" value={wide} onValueChange={(v) => { setWide(v); note('long', v); }}>
      <SelectOption value="long">{long}</SelectOption>
      <SelectOption value="short">Short</SelectOption>
    </Select>
    <div data-testid="scroller" style={{ height: 160, overflow: 'auto', border: '1px solid gray' }}>
      <div style={{ height: 300 }}>filler</div>
      <Select aria-label="Edge" value={edge} onValueChange={(v) => { setEdge(v); note('edge', v); }}>
        {many.map((m) => <SelectOption key={m} value={m}>{m}</SelectOption>)}
      </Select>
      <div style={{ height: 20 }} />
    </div>
    <div style={{ height: 1200 }}>scroll filler</div>
    <output id="log">{log.join(',')}</output>
  </div>;
}

createRoot(document.getElementById('fixture')!).render(<Fixture />);
