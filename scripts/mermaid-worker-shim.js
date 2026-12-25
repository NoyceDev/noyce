// The end of web/public/vendor/mermaid-worker.js: Mermaid's own file, then this. Built by
// scripts/build-local-console.mjs. A diagram is written by an agent, so it runs strict (no links,
// no pictures from outside, no HTML), within limits, and the page stops the worker when it is slow.
(() => {
  const { mermaid } = self;
  self.onmessage = async (event) => {
    const { id, source, dark } = event.data;
    try {
      mermaid.initialize({ startOnLoad: false, securityLevel: 'stricter', theme: dark ? 'dark' : 'default', maxTextSize: 20000, maxEdges: 500 });
      const { svg } = await mermaid.render(id, source);
      self.postMessage({ id, svg });
    } catch (error) {
      self.postMessage({ id, error: String((error && error.message) || error).split('\n')[0].slice(0, 160).replace(/\.$/, '') });
    }
  };
  self.postMessage({ ready: true });
})();
