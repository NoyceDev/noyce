try {
      const root = document.documentElement;
      const savedTheme = localStorage.getItem('noyce-theme');
      // Dark unless the person chose otherwise; System follows the computer.
      if (savedTheme !== 'system') root.dataset.theme = savedTheme === 'light' ? 'light' : 'dark';
      if (localStorage.getItem('noyce-contrast') === 'high') root.dataset.contrast = 'high';
      const side = root.dataset.theme || (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark');
      const ground = localStorage.getItem('noyce-ground-' + side);
      if (/^#[0-9a-f]{6}$/.test(ground)) root.style.setProperty('--canvas', ground);
      const size = localStorage.getItem('noyce-text-size');
      if (/^(0\.93|1\.1|1\.2)$/.test(size)) root.style.setProperty('--text-scale', size);
    } catch (_) {}
