import tseslint from "typescript-eslint";

// Existing files carry `eslint-disable-next-line react-hooks/exhaustive-deps`;
// define it as a no-op so ESLint does not report the disable comment as an unknown rule.
const legacyDisableDefinitions = {
  plugins: {
    "react-hooks": {
      rules: {
        "exhaustive-deps": { create: () => ({}) },
      },
    },
  },
};

export default [
  {
    files: ["src/features/**/*.{ts,tsx}"],
    ...legacyDisableDefinitions,
    languageOptions: {
      parser: tseslint.parser,
      parserOptions: {
        ecmaVersion: "latest",
        sourceType: "module",
        ecmaFeatures: { jsx: true },
      },
    },
    rules: {
      "no-restricted-syntax": [
        "error",
        {
          selector: 'JSXOpeningElement[name.name="button"]',
          message:
            'Raw <button> is restricted in ui/src/features/** (G7). fix: use Button from ui/src/components/index.ts — import { Button } from "../../components"; for icon-only actions use IconButton from the same entry.',
        },
        {
          selector: 'JSXOpeningElement[name.name="input"]',
          message:
            'Raw <input> is restricted in ui/src/features/** (G7). fix: use Input from ui/src/components/index.ts — import { Input } from "../../components"; checkbox/radio/toggle/slider use Checkbox/Radio/Toggle/Slider from the same entry.',
        },
        {
          selector: 'JSXOpeningElement[name.name="select"]',
          message:
            'Raw <select> is restricted in ui/src/features/** (G7). fix: use Select from ui/src/components/index.ts — import { Select } from "../../components" (same <option> children API: id, value, onChange(value)).',
        },
        {
          selector: 'JSXOpeningElement[name.name="textarea"]',
          message:
            'Raw <textarea> is restricted in ui/src/features/** (G7). fix: planned entry ui/src/components/Textarea.tsx (exported from ui/src/components/index.ts; useAutoGrowTextarea at ui/src/components/useAutoGrowTextarea.ts already exists) — do not write a parallel helper; ask the orchestrator.',
        },
        {
          selector: 'JSXOpeningElement[name.name="img"]',
          message:
            'Raw <img> is restricted in ui/src/features/** (G7/UI-R30). fix: use Thumb from ui/src/components/Thumb.tsx (exported from ui/src/components/index.ts) or CoverImage from ui/src/components/works/CoverImage.tsx; decorative images (login wallpaper/logo, clipboard ambient) are frozen in ui/tests/unit/guards/r30-thumb-allowlist.json — do not add a new raw <img> site.',
        },
        {
          selector: 'JSXOpeningElement[name.name="dialog"]',
          message:
            'Raw <dialog> is restricted in ui/src/features/** (G7/UI-R25). fix: use Dialog from ui/src/components/Dialog.tsx (exported from ui/src/components/index.ts; only Dialog.tsx may render <dialog>; props open, title, onClose, footer, children, focus trap and Escape) or ConfirmDialog from ui/src/components/ConfirmDialog.tsx for destructive confirmations.',
        },
        {
          selector: 'CallExpression[callee.name="confirm"]',
          message:
            'confirm() is restricted in ui/src/features/** (G7/UI-R25). fix: use ConfirmDialog from ui/src/components/ConfirmDialog.tsx (tiered light/destructive/irreversible confirmation over the shared Dialog from ui/src/components/Dialog.tsx) — never a native confirm().',
        },
        {
          selector:
            'CallExpression[callee.object.name="window"][callee.property.name="confirm"]',
          message:
            'window.confirm() is restricted in ui/src/features/** (G7/UI-R25). fix: use ConfirmDialog from ui/src/components/ConfirmDialog.tsx (tiered light/destructive/irreversible confirmation over the shared Dialog from ui/src/components/Dialog.tsx) — never a native confirm().',
        },
        {
          selector: 'CallExpression[callee.name="fetch"]',
          message:
            'fetch() is restricted in ui/src/features/** (G7). fix: call the port passed from ui/src/app/** (wire the adapter via ui/src/ipc/index.ts; raw network belongs in ui/src/ipc/client.ts); features must not import ui/src/ipc/**.',
        },
        {
          selector:
            'CallExpression[callee.object.name="window"][callee.property.name="fetch"]',
          message:
            'window.fetch() is restricted in ui/src/features/** (G7). fix: call the port passed from ui/src/app/** (wire the adapter via ui/src/ipc/index.ts; raw network belongs in ui/src/ipc/client.ts); features must not import ui/src/ipc/**.',
        },
        {
          selector: 'CallExpression[callee.name="toast"]',
          message:
            'Direct toast() is restricted in ui/src/features/** (G7/UI-R17). fix: planned entry reportOutcome (ui/src/domain/outcome.ts, not yet implemented) — do not write a parallel helper; ask the orchestrator.',
        },
        {
          selector:
            'JSXAttribute[name.name="style"] Property[key.name="zIndex"] > Literal',
          message:
            "Literal zIndex in a JSX style prop is restricted in ui/src/features/** (G7/UI-R21). fix: use a shared overlay from ui/src/components/index.ts (Dialog, Toast) or a --z-* token from ui/src/components/styles/tokens.css (e.g. var(--z-dialog)).",
        },
        {
          selector:
            'JSXAttribute[name.name="style"] Property[key.name=/^(transition|transitionDuration|animation|animationDuration)$/] > Literal[value=/[0-9]+(\\.[0-9]+)?m?s/]',
          message:
            "Literal transition/animation duration in a JSX style prop is restricted in ui/src/features/** (G7/UI-R20). fix: use CSS motion tokens from ui/src/components/styles/tokens.css (var(--motion-duration-fast|normal|slow)) or constants from ui/src/components/motion.ts (e.g. SPRING_SNAPPY_EASING).",
        },
      ],
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: ["**/ipc", "**/ipc/**", "ui/src/ipc", "ui/src/ipc/**"],
              message:
                "Importing ui/src/ipc/** from ui/src/features/** is restricted (G7/FE-AC-09). fix: declare the port in the feature's state/types and wire the adapter from ui/src/app/** via ui/src/ipc/index.ts; features receive ports as props or hook parameters.",
            },
          ],
        },
      ],
    },
  },
];
