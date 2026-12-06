import { defineConfig, globalIgnores } from "eslint/config";
import nextVitals from "eslint-config-next/core-web-vitals";
import nextTs from "eslint-config-next/typescript";

const eslintConfig = defineConfig([
  ...nextVitals,
  ...nextTs,
  // Override default ignores of eslint-config-next.
  globalIgnores([
    // Default ignores of eslint-config-next:
    ".next/**",
    ".next-e2e/**",
    "out/**",
    "build/**",
    "playwright-report/**",
    "test-results/**",
    ".playwright/**",
    "next-env.d.ts",
    // Separate Laravel for Rust app with its own toolchain and lint config.
    "laravel-rust/**",
  ]),
]);

export default eslintConfig;
