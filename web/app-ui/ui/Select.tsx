import { Children, isValidElement, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import { Icon } from './Icon';

type Option = { value: string | number; disabled?: boolean; children: ReactNode };

export function SelectOption(_props: Option) { return null; }

export function Select({ id, className, style, title, 'aria-label': label, value, disabled, autoFocus, onValueChange, children }: {
  id?: string;
  className?: string;
  style?: CSSProperties;
  /** Tooltip, e.g. the full value when it is cut short. */
  title?: string;
  'aria-label': string;
  value: string | number;
  disabled?: boolean;
  autoFocus?: boolean;
  onValueChange: (value: string) => void;
  children: ReactNode;
}) {
  const listId = useId();
  const triggerId = id ?? listId + '-trigger';
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLSpanElement>(null);
  const search = useRef({ text: '', time: 0 });
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const options = Children.toArray(children).flatMap((child) =>
    isValidElement<Option>(child) && child.type === SelectOption ? [child.props] : []);
  const enabled = options.flatMap((option, index) => option.disabled ? [] : [index]);
  const selected = options.findIndex((option) => String(option.value) === String(value));
  const available = !disabled && enabled.length > 0;
  const expanded = available && open;
  const initial = enabled.includes(selected) ? selected : enabled[0];
  const optionId = (index: number) => listId + '-option-' + index;

  useLayoutEffect(() => {
    const anchor = trigger.current;
    const popup = list.current;
    if (!expanded || !anchor || !popup) return;
    const viewport = window.visualViewport;
    const position = () => {
      const rect = anchor.getBoundingClientRect();
      const left = viewport?.offsetLeft ?? 0;
      const top = viewport?.offsetTop ?? 0;
      const width = viewport?.width ?? window.innerWidth;
      const below = top + (viewport?.height ?? window.innerHeight) - rect.bottom - 12;
      const above = rect.top - top - 12;
      popup.style.minWidth = Math.min(rect.width, width - 16) + 'px';
      popup.style.maxWidth = width - 16 + 'px';
      popup.style.maxHeight = Math.max(0, Math.min(320, Math.max(above, below))) + 'px';
      popup.style.left = Math.max(left + 8, Math.min(rect.left, left + width - popup.offsetWidth - 8)) + 'px';
      popup.style.top = (below >= above || popup.offsetHeight <= below
        ? rect.bottom + 4 : rect.top - popup.offsetHeight - 4) + 'px';
    };
    const dismiss = (event: PointerEvent) => {
      if (event.target instanceof Node && !anchor.contains(event.target) && !popup.contains(event.target)) setOpen(false);
    };
    // A scroll anywhere outside the list closes it, as a native menu would; scrolling the list itself stays open.
    // Opening can fire a scroll event on an ancestor whose position did not change; only a real move closes the list.
    const resting = new Map<Element, [number, number]>();
    for (let el: Element | null = anchor; el; el = el.parentElement) resting.set(el, [el.scrollLeft, el.scrollTop]);
    const root = document.scrollingElement;
    if (root) resting.set(root, [root.scrollLeft, root.scrollTop]);
    const scrolled = (event: Event) => {
      if (event.target instanceof Node && popup.contains(event.target)) return;
      const moved = event.target instanceof Document ? document.scrollingElement : event.target;
      const was = moved instanceof Element ? resting.get(moved) : undefined;
      if (moved instanceof Element && was && was[0] === moved.scrollLeft && was[1] === moved.scrollTop) return;
      if (event.target === anchor || event.target instanceof Node && event.target.contains(anchor)) setOpen(false);
    };
    popup.showPopover();
    position();
    document.addEventListener('pointerdown', dismiss, true);
    window.addEventListener('resize', position);
    window.addEventListener('scroll', scrolled, true);
    viewport?.addEventListener('resize', position);
    viewport?.addEventListener('scroll', position);
    return () => {
      popup.hidePopover();
      document.removeEventListener('pointerdown', dismiss, true);
      window.removeEventListener('resize', position);
      window.removeEventListener('scroll', scrolled, true);
      viewport?.removeEventListener('resize', position);
      viewport?.removeEventListener('scroll', position);
    };
  }, [expanded]);

  useLayoutEffect(() => {
    // Scroll only the list itself: scrollIntoView would also scroll a scrollable ancestor, which reads as a page scroll and closes the list.
    const popup = list.current;
    const row = popup?.querySelector<HTMLElement>('[data-active]');
    if (!expanded || !popup || !row) return;
    if (row.offsetTop < popup.scrollTop) popup.scrollTop = row.offsetTop;
    else if (row.offsetTop + row.offsetHeight > popup.scrollTop + popup.clientHeight) popup.scrollTop = row.offsetTop + row.offsetHeight - popup.clientHeight;
  }, [active, expanded]);

  const show = (index: number) => {
    search.current = { text: '', time: 0 };
    setActive(index);
    setOpen(true);
  };
  const choose = (index: number) => {
    setOpen(false);
    if (enabled.includes(index) && index !== selected) onValueChange(String(options[index].value));
  };
  const keyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    const { key } = event;
    switch (key) {
      case 'ArrowDown':
      case 'ArrowUp':
        if (!expanded) show(selected === -1 && key === 'ArrowUp' ? enabled.at(-1)! : initial);
        else setActive(enabled[Math.max(0, Math.min(enabled.length - 1, enabled.indexOf(active) + (key === 'ArrowDown' ? 1 : -1)))]);
        break;
      case 'Home':
      case 'End': {
        const next = key === 'Home' ? enabled[0] : enabled.at(-1)!;
        if (expanded) setActive(next);
        else show(next);
        break;
      }
      case 'Enter':
      case ' ':
        if (expanded) choose(active);
        else show(initial);
        break;
      case 'Escape':
        if (!expanded) return;
        event.stopPropagation();
        setOpen(false);
        break;
      case 'Tab':
        setOpen(false);
        return;
      default: {
        if (key.length !== 1 || event.altKey || event.ctrlKey || event.metaKey) return;
        const now = Date.now();
        const letter = key.toLocaleLowerCase();
        const previous = now - search.current.time < 700 ? search.current.text : '';
        const query = previous === letter ? letter : previous + letter;
        const start = enabled.indexOf(expanded ? active : selected) + (query.length === 1 ? 1 : 0);
        const match = [...enabled.slice(Math.max(0, start)), ...enabled.slice(0, Math.max(0, start))].find((item) =>
          Children.toArray(options[item].children).join('').trim().toLocaleLowerCase().startsWith(query));
        if (!expanded) show(match ?? initial);
        else if (match !== undefined) setActive(match);
        search.current = { text: query, time: now };
        break;
      }
    }
    event.preventDefault();
    event.stopPropagation();
  };

  return <>
    <button ref={trigger} id={triggerId} type="button" role="combobox" className={`control-select${className ? ' ' + className : ''}`}
      style={style} title={title} disabled={!available} autoFocus={autoFocus} aria-label={label}
      aria-expanded={expanded} aria-controls={listId}
      aria-activedescendant={expanded && enabled.includes(active) ? optionId(active) : undefined}
      onKeyDown={keyDown} onBlur={() => setOpen(false)}
      onClick={() => { trigger.current?.focus(); if (expanded) setOpen(false); else show(initial); }}>
      <span className="control-select-value">{selected === -1 && value && options.length > 0 ? value : options[Math.max(selected, 0)]?.children}</span>
      <Icon name="chevronDown" size={14} />
    </button>
    <span ref={list} id={listId} role="listbox" aria-label={label} popover="manual" className="control-options">
      {expanded && options.map((option, index) => <span key={option.value} id={optionId(index)} role="option"
        aria-selected={selected === index} aria-disabled={option.disabled || undefined}
        data-active={active === index ? '' : undefined}
        onMouseDown={(event) => event.preventDefault()}
        onClick={(event) => { event.preventDefault(); if (!option.disabled) choose(index); }}>
        {option.children}
      </span>)}
    </span>
  </>;
}
