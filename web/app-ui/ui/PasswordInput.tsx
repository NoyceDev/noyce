// A password or PIN field with an eye icon to show or hide what was typed.
import { type InputHTMLAttributes, useState } from 'react';
import { Icon } from './Icon';

export function PasswordInput(props: Omit<InputHTMLAttributes<HTMLInputElement>, 'type'>) {
  const [shown, setShown] = useState(false);
  return (
    <span style={{ position: 'relative', display: 'block' }}>
      <input {...props} type={shown ? 'text' : 'password'} style={{ ...props.style, paddingRight: 44, width: '100%', boxSizing: 'border-box' }} />
      <button type="button" aria-label={shown ? 'Hide' : 'Show'} aria-pressed={shown} aria-controls={props.id} title={shown ? 'Hide' : 'Show'} onClick={() => setShown((v) => !v)}
        style={{ position: 'absolute', right: 4, top: '50%', transform: 'translateY(-50%)', width: 36, height: 36, display: 'grid', placeItems: 'center', border: 0, borderRadius: 8, background: 'transparent', color: 'inherit', opacity: 0.75, cursor: 'pointer' }}>
        <Icon name={shown ? 'eyeOff' : 'eye'} size={18} />
      </button>
    </span>
  );
}
