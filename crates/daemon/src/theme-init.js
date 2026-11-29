try {
      const savedTheme = localStorage.getItem('gnomcode-theme');
      if (savedTheme === 'light' || savedTheme === 'dark') document.documentElement.dataset.theme = savedTheme;
      if (localStorage.getItem('gnomcode-contrast') === 'high') document.documentElement.dataset.contrast = 'high';
    } catch (_) {}
