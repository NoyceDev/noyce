// The relay needs `ws`, which it installs for itself where it runs. Here it gets the one Playwright brings along.
import { registerHooks } from 'node:module';

const source = `import { createRequire } from 'node:module';
const { ws, wsServer } = createRequire(${JSON.stringify(import.meta.url)})('playwright-core/lib/utilsBundle');
export const WebSocket = ws, WebSocketServer = wsServer;`;
const stand = `data:text/javascript,${encodeURIComponent(source)}`;
registerHooks({ resolve: (name, context, next) => (name === 'ws' ? { url: stand, shortCircuit: true } : next(name, context)) });
