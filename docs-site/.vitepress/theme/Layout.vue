<script setup>
import { useData } from 'vitepress'
import DefaultTheme from 'vitepress/theme-without-fonts'

const { theme, frontmatter, page } = useData()
</script>

<template>
  <DefaultTheme.Layout>
    <template #nav-bar-title-after>
      <span v-if="theme.prerelease" class="prerelease">pre-release</span>
    </template>
    <template #layout-bottom>
      <footer
        class="site-footer"
        :class="{ 'beside-sidebar': frontmatter.layout !== 'HomePage' && !page.isNotFound }"
      >
        <div class="site-footer-inner">
          <p>
            An independent open-source project by <a href="https://github.com/BRF-Tech">BRF Tech</a>,
            <a href="https://github.com/BRF-Tech/cognate-laravel/blob/main/LICENSE">MIT licensed</a>.
            <a href="https://github.com/BRF-Tech/cognate-laravel">Source on GitHub</a>.
          </p>
          <p>
            Not affiliated with, endorsed by or sponsored by Laravel Holdings Inc., the Filament project,
            the Rust Foundation or Google LLC. "Laravel" is a trademark of Laravel Holdings Inc. "Rust" is
            a trademark of the Rust Foundation. Go is a trademark of Google LLC.
          </p>
        </div>
      </footer>
    </template>
  </DefaultTheme.Layout>
</template>
