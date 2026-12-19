import js from '@eslint/js'
import globals from 'globals'
import reactHooks from 'eslint-plugin-react-hooks'
import reactRefresh from 'eslint-plugin-react-refresh'
import tseslint from 'typescript-eslint'
import { defineConfig, globalIgnores } from 'eslint/config'

const gripsou = {
  rules: {
    'test-in-tests': {
      meta: { type: 'problem', schema: [], messages: { place: 'Test files live in tests/.' } },
      create(context) {
        return { Program: (node) => context.report({ node, messageId: 'place' }) }
      },
    },
  },
}

export default defineConfig([
  globalIgnores(['dist']),
  {
    files: ['**/*.{ts,tsx}'],
    extends: [
      js.configs.recommended,
      tseslint.configs.recommended,
      reactHooks.configs.flat.recommended,
      reactRefresh.configs.vite,
    ],
    languageOptions: {
      globals: globals.browser,
    },
  },
  {
    files: ['**/*.{test,spec}.{js,ts,tsx}'],
    ignores: ['tests/**'],
    plugins: { gripsou },
    rules: { 'gripsou/test-in-tests': 'error' },
  },
])
