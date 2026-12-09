#!/usr/bin/env node
import { spawn } from "child_process";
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
  const child = spawn(binaryPath, process.argv.slice(2), { stdio: "inherit", shell: false });

  // Forward termination to serum so stopping the wrapper never leaves it
  // running (it may be in the middle of paid provider calls).
  const signals: NodeJS.Signals[] = ["SIGINT", "SIGTERM", "SIGHUP"];
  for (const sig of signals) {
    process.on(sig, () => {
      if (!child.killed) child.kill(sig);
    });
  }

  child.on("error", (err: NodeJS.ErrnoException) => {
    if (err.code === "ENOENT") console.error(`Failed to execute serum: binary not found at ${binaryPath}`);
    else if (err.code === "EACCES") console.error(`Failed to execute serum: permission denied for ${binaryPath}`);
    else console.error(`Failed to execute serum: ${err.message}`);
    process.exit(1);
  });

  child.on("exit", (code, signal) => {
    if (signal) {
      // Re-raise the same signal so callers (shells, CI) see how it ended.
      for (const sig of signals) process.removeAllListeners(sig);
      process.kill(process.pid, signal);
      return;
    }
    process.exit(code ?? 1);
  });
}

main();
