#!/usr/bin/env node
import { spawnSync } from "child_process";
import { existsSync } from "fs";
import { join, dirname } from "path";

const PLATFORMS: Record<string, string> = { darwin: "darwin", linux: "linux", win32: "win32" };
const ARCHS: Record<string, string> = { x64: "x64", arm64: "arm64" };

function resolvePackage(packageName: string): string | null {
  try {
    return require.resolve(`${packageName}/package.json`);
  } catch {
    return null;
  }
}

function getBinaryPath(): string {
  // Escape hatch for local builds and unusual platforms.
  const override = process.env.SERUM_BINARY;
  if (override) return override;

  const platform = PLATFORMS[process.platform];
  const arch = ARCHS[process.arch];

  if (!platform || !arch) {
    console.error(`Unsupported platform: ${process.platform}-${process.arch}`);
    console.error("Supported: linux-x64, linux-arm64, darwin-x64, darwin-arm64, win32-x64");
    process.exit(1);
  }

  const packageName = `@agentskillspro/serum-${platform}-${arch}`;
  const binaryName = process.platform === "win32" ? "serum.exe" : "serum";

  const packagePath = resolvePackage(packageName);
  if (packagePath) {
    const binPath = join(dirname(packagePath), "bin", binaryName);
    if (existsSync(binPath)) return binPath;
  }

  const alternativePaths = [
    join(__dirname, "..", "node_modules", packageName, "bin", binaryName),
    join(__dirname, "..", "..", "..", packageName, "bin", binaryName),
  ];
  for (const altPath of alternativePaths) {
    if (existsSync(altPath)) return altPath;
  }

  console.error(`serum binary not found for ${platform}-${arch}.`);
  console.error("Try reinstalling:  npm uninstall @agentskillspro/serum && npm install @agentskillspro/serum");
  console.error("Or install via cargo:  cargo install serum-cli");
  process.exit(1);
}

function main(): void {
  const binaryPath = getBinaryPath();
  const args = process.argv.slice(2);
  const result = spawnSync(binaryPath, args, { stdio: "inherit", shell: false });

  if (result.error) {
    const code = (result.error as NodeJS.ErrnoException).code;
    if (code === "ENOENT") console.error(`Failed to execute serum: binary not found at ${binaryPath}`);
    else if (code === "EACCES") console.error(`Failed to execute serum: permission denied for ${binaryPath}`);
    else console.error(`Failed to execute serum: ${result.error.message}`);
    process.exit(1);
  }
  process.exit(result.status ?? 1);
}

main();
