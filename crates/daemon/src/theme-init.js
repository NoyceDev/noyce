try {
      const savedTheme = localStorage.getItem('noyce-theme');
      if (savedTheme === 'light' || savedTheme === 'dark') document.documentElement.dataset.theme = savedTheme;
      if (localStorage.getItem('noyce-contrast') === 'high') document.documentElement.dataset.contrast = 'high';
    } catch (_) {}
