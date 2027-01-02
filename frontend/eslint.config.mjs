import { defineConfig, globalIgnores } from "eslint/config";
import nextVitals from "eslint-config-next/core-web-vitals";
import nextTs from "eslint-config-next/typescript";

// The browser's own dialogs block the page and look out of place: questions
// go through components/shared/ConfirmDialog (confirmDialog, choose).
const nativeDialogs = ["confirm", "alert", "prompt"];
const nativeDialogMessage = "Use Rave's own dialog (confirmDialog or choose from components/shared/ConfirmDialog) instead.";

// Dates and times the user types go through components/shared/DateTimeField, which
// follows the Date format setting (ISO typed as 2026-12-03); the browser's own
// field writes them in the browser's language whatever the setting says.
const nativeDateFields = {
  selector: "JSXOpeningElement[name.name='input'] > JSXAttribute[name.name='type'][value.value=/^(date|datetime-local|time|month|week)$/]",
  message: "Use DateTimeField from components/shared/DateTimeField so the Date format setting (ISO) holds.",
};

const eslintConfig = defineConfig([
  ...nextVitals,
  ...nextTs,
  {
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["src/**/__tests__/**", "src/**/*.test.{ts,tsx}"],
    rules: {
      "no-restricted-globals": ["error", ...nativeDialogs.map((name) => ({ name, message: nativeDialogMessage }))],
      "no-restricted-properties": [
        "error",
        ...["window", "globalThis", "self"].flatMap((object) =>
          nativeDialogs.map((property) => ({ object, property, message: nativeDialogMessage })),
        ),
      ],
      "no-restricted-syntax": ["error", nativeDateFields],
    },
  },
  {
    // The one place the browser's date field is used: as DateTimeField's picker.
    files: ["src/components/shared/DateTimeField.tsx"],
    rules: { "no-restricted-syntax": "off" },
  },
  // Override default ignores of eslint-config-next.
  globalIgnores([
    // Default ignores of eslint-config-next:
    ".next/**",
    "out/**",
    "public/pdfjs/**", // Third-party assets copied by scripts/copy-pdfjs.mjs.
    "public/translate/bergamot-translator.js", // Bergamot's glue from Firefox, kept as it is (MPL-2.0).
    "build/**",
    "next-env.d.ts",
  ]),
]);

export default eslintConfig;
