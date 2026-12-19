import js from '@eslint/js'
import globals from 'globals'
import reactHooks from 'eslint-plugin-react-hooks'
import reactRefresh from 'eslint-plugin-react-refresh'
import tseslint from 'typescript-eslint'
import { defineConfig, globalIgnores } from 'eslint/config'

const directive = /^\s*(eslint-disable|eslint-enable|\/ <reference )/

const gripsou = {
  rules: {
    'no-comments': {
      meta: { type: 'suggestion', schema: [], messages: { comment: 'Comments are not allowed.' } },
      create(context) {
        return {
          Program() {
            for (const comment of context.sourceCode.getAllComments()) {
              if (!directive.test(comment.value)) context.report({ loc: comment.loc, messageId: 'comment' })
            }
          },
        }
      },
    },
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
    files: ['**/*.{js,ts,tsx}'],
    plugins: { gripsou },
    rules: { 'gripsou/no-comments': 'error', 'no-empty': ['error', { allowEmptyCatch: true }] },
  },
  {
    files: ['**/*.{test,spec}.{js,ts,tsx}'],
    ignores: ['tests/**'],
    plugins: { gripsou },
    rules: { 'gripsou/test-in-tests': 'error' },
  },
])
