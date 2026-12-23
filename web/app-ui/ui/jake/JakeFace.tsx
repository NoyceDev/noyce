// Jake himself. He moves where he talks and in the navigation; everywhere else his still mark.
import { useEffect, useRef } from 'react';
import type { JakeMood } from '../../data/jake';
import { mountJake } from './motion.mjs';

/** His head, still, for small places. The words next to it name him. */
export function JakeMark({ size = 18 }: { size?: number }) {
  return (
    <svg className="jake-mark" viewBox="46 40 208 208" width={size} height={size} aria-hidden="true">
      <path fill="#DD9064" d="M60 132 82 50l52 52ZM240 132 218 50l-52 52Z" />
      <path fill="#DD9064" d="M56 138q0-42 44-42h100q44 0 44 42v52a44 44 0 0 1-44 44H100a44 44 0 0 1-44-44Z" />
      <path fill="#1B1512" d="M116 137a15 15 0 0 1 15 15v20a15 15 0 0 1-30 0v-20a15 15 0 0 1 15-15ZM184 137a15 15 0 0 1 15 15v20a15 15 0 0 1-30 0v-20a15 15 0 0 1 15-15Z" />
    </svg>
  );
}

export function JakeFace({ mood, outfit, size, follow = false, close = false }: { mood: JakeMood; /** What the desktop says he wears; nothing while it has not said. */ outfit?: string; size: number; follow?: boolean; /** Only his head, as an icon. */ close?: boolean }) {
  const box = useRef<HTMLSpanElement>(null);
  const face = useRef<ReturnType<typeof mountJake> | null>(null);
  const first = useRef({ mood, outfit });
  useEffect(() => {
    if (!box.current) return undefined;
    face.current = mountJake(box.current, { ...first.current, followPointer: follow, close });
    return () => { face.current?.destroy(); face.current = null; };
  }, [follow, close]);
  useEffect(() => {
    if (face.current && face.current.mood !== mood) face.current.setMood(mood);
    if (outfit) face.current?.setOutfit(outfit);
    first.current = { mood, outfit };
  }, [mood, outfit]);
  return <span ref={box} className="jake-face" style={{ width: size, height: size }} aria-hidden="true" />;
}
