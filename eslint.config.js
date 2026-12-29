import js from '@eslint/js'
import globals from 'globals'

export default [
  {
    ignores: [
      '**/node_modules/**',
      '**/target/**',
      'src-tauri/**',
      'release-artifacts/**',
      'release-evidence/**',
    ],
  },

  js.configs.recommended,

  {
    languageOptions: { globals: { ...globals.node, chrome: 'readonly', document: 'readonly' } },
    rules: {
      'prefer-const': ['error', { ignoreReadBeforeAssign: true }],
      'no-useless-assignment': 'off',
      'no-eval': 'error',
      'no-implied-eval': 'error',
      'no-new-func': 'error',
      'no-unused-expressions': 'error',
      'no-var': 'error',
    },
  },
]
