// A password or PIN field with an eye icon to show or hide what was typed.
import { type InputHTMLAttributes, useState } from 'react';
import { Icon } from './Icon';

export function PasswordInput(props: Omit<InputHTMLAttributes<HTMLInputElement>, 'type'>) {
  const [shown, setShown] = useState(false);
  return (
    // The wrapper is exactly the input's box (no margin), so the eye centres on the field itself.
    <span style={{ position: 'relative', display: 'flex', alignItems: 'stretch', width: '100%', minWidth: 0, flex: '1 1 auto' }}>
      <input {...props} type={shown ? 'text' : 'password'} style={{ ...props.style, paddingRight: 44, width: '100%', boxSizing: 'border-box', margin: 0 }} />
      <button type="button" className="icon-btn" aria-label={shown ? 'Hide' : 'Show'} aria-pressed={shown} aria-controls={props.id} title={shown ? 'Hide' : 'Show'} onClick={() => setShown((v) => !v)}
        style={{ position: 'absolute', right: 0, top: 0, bottom: 0, width: 44, height: 'auto', minHeight: 0, margin: 0, padding: 0, display: 'grid', placeItems: 'center', border: 0, borderRadius: 'inherit', background: 'transparent', color: 'inherit', opacity: 0.75, cursor: 'pointer' }}>
        <Icon name={shown ? 'eyeOff' : 'eye'} size={18} />
      </button>
    </span>
  );
}
