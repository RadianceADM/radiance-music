import { defineConfig } from "vitest/config";

export default defineConfig({ test: { include: ["app/test/**/*.test.ts"], setupFiles: ["app/test/setup.ts"], environment: "node" } });
