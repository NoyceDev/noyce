// The last check on a drawing before it goes into the page, on its own (diagrams.spec.ts).
import { safeSvg } from '../../app-ui/ui/rich-draw';

(window as unknown as { safeSvg: (text: string) => string }).safeSvg = (text) => safeSvg(text)?.outerHTML ?? '';
