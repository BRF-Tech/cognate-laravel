import { defineConfig } from 'vitepress'
import { prerelease } from '../release.mjs'
import { github, plainMarkdown, repo, sidebar, slugify } from './pages.mjs'
import { readme, site } from './readme.mjs'

const { links, version } = readme()
const description =
  'Put Laravel Rust, Laravel Go or both in front of your Laravel PHP app, and run them as one site: one login, requests checked before they reach PHP, and PHP behind for the rest.'

export default defineConfig({
  srcDir: 'src',
  lang: 'en',
  title: 'Cognate for Laravel',
  titleTemplate: ':title | Cognate for Laravel',
  description,
  cleanUrls: true,
  sitemap: prerelease ? undefined : { hostname: site },
  head: [
    ['link', { rel: 'icon', href: '/mark.svg', type: 'image/svg+xml' }],
    ['meta', { name: 'theme-color', media: '(prefers-color-scheme: light)', content: '#f5f7f6' }],
    ['meta', { name: 'theme-color', media: '(prefers-color-scheme: dark)', content: '#111816' }],
    ...(prerelease ? [['meta', { name: 'robots', content: 'noindex' }]] : []),
  ],
  transformHead({ page, title, description }) {
    if (page === '404.md') return []
    const url = `${site}/${page.replace(/(^|\/)index\.md$/, '$1').replace(/\.md$/, '')}`
    return [
      ['link', { rel: 'canonical', href: url }],
      ['meta', { property: 'og:type', content: 'website' }],
      ['meta', { property: 'og:url', content: url }],
      ['meta', { property: 'og:title', content: title }],
      ['meta', { property: 'og:description', content: description }],
    ]
  },
  markdown: {
    anchor: { slugify },
    theme: { light: 'github-light-high-contrast', dark: 'github-dark-high-contrast' },
    languageAlias: { caddyfile: 'nginx' },
    config: plainMarkdown,
  },
  vite: { server: { fs: { allow: [repo] } } },
  themeConfig: {
    prerelease,
    logo: { src: '/mark.svg', alt: '' },
    siteTitle: 'Cognate for Laravel',
    nav: [
      { text: 'Getting started', link: '/docs/getting-started' },
      {
        text: 'Guides',
        items: [
          { text: 'What works', link: '/docs/coverage' },
          { text: 'Bridge', link: '/docs/bridge' },
          { text: 'Generator', link: '/docs/generate' },
          { text: 'Go target', link: '/docs/go' },
          { text: 'Comparing with PHP', link: '/docs/diff' },
        ],
      },
      { text: 'All docs', link: '/docs/', activeMatch: '^/docs/$' },
      { text: version, items: links },
    ],
    socialLinks: [{ icon: 'github', link: github, ariaLabel: 'Cognate on GitHub' }],
    sidebar: { '/docs/': sidebar },
    outline: { level: [2, 3], label: 'On this page' },
    editLink: {
      pattern: ({ filePath }) =>
        filePath === 'docs/index.md'
          ? 'https://github.com/BRF-Tech/cognate-laravel/edit/main/docs-site/src/docs/index.md'
          : `https://github.com/BRF-Tech/cognate-laravel/edit/main/${filePath}`,
      text: 'Edit this page on GitHub',
    },
    search: { provider: 'local' },
    notFound: {
      title: 'Page not found',
      quote: 'This address has no page. The documentation index lists all of them.',
      linkText: 'Go to the home page',
      linkLabel: 'Go to the home page',
    },
  },
})
