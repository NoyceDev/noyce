/** @type {import('tailwindcss').Config} */
module.exports = {
  content: [
    "./app/**/*.{js,ts,jsx,tsx,mdx}",
  ],
  // The console (app-ui) runs on this site and has its own classes with these names. Tailwind makes
  // a utility from any word in the site's source; "outline" drew a thick ring around phone buttons.
  blocklist: ['outline', 'table', 'inline', 'filter'],
  theme: {
    extend: {
      colors: {
        bg: 'var(--sp-bg)',
        card: 'var(--sp-surface)',
        border: 'var(--sp-border)',
        accent: 'var(--sp-primary)',
        green: '#bcd1c1',
        yellow: '#d29922',
        red: 'var(--sp-primary)',
        muted: 'var(--sp-text-3)',
      },
      fontFamily: {
        sans: ['var(--sp-font-sans)'],
        mono: ['var(--sp-font-mono)'],
      },
    },
  },
  plugins: [],
}
