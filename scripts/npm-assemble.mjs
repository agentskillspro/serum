#!/usr/bin/env node
// Assemble the npm packages for a release.
//
//   node scripts/npm-assemble.mjs <version> <dist-dir> <out-dir>
//
// <dist-dir> holds the release archives (serum-<platform>.tar.gz / .zip).
// Writes <out-dir>/serum-<npm-platform>/ (one per archive found) and
// <out-dir>/serum/ (the wrapper, built, with optionalDependencies pinned to
// <version>). Fails if the wrapper would reference a platform package that
// was not assembled.
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const [version, distDir, outDir] = process.argv.slice(2);
if (!version || !distDir || !outDir) {
  console.error("usage: npm-assemble.mjs <version> <dist-dir> <out-dir>");
  process.exit(2);
}

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const PLATFORMS = [
  // [release archive name, npm os, npm cpu, binary]
  ["linux-x86_64", "linux", "x64", "serum"],
  ["linux-arm64", "linux", "arm64", "serum"],
  ["darwin-x86_64", "darwin", "x64", "serum"],
  ["darwin-arm64", "darwin", "arm64", "serum"],
  ["windows-x86_64", "win32", "x64", "serum.exe"],
];

const wrapperSrc = join(root, "packages/npm/serum");
const wrapperPkg = JSON.parse(readFileSync(join(wrapperSrc, "package.json"), "utf8"));
rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });

const assembled = [];
for (const [build, os, cpu, bin] of PLATFORMS) {
  const tgz = join(distDir, `serum-${build}.tar.gz`);
  const zip = join(distDir, `serum-${build}.zip`);
  if (!existsSync(tgz) && !existsSync(zip)) continue;
  const name = `@agentskillspro/serum-${os}-${cpu}`;
  const dir = join(outDir, `serum-${os}-${cpu}`);
  mkdirSync(join(dir, "bin"), { recursive: true });
  if (existsSync(tgz)) execFileSync("tar", ["-xzf", tgz, "-C", join(dir, "bin")]);
  else execFileSync("unzip", ["-q", zip, "-d", join(dir, "bin")]);
  if (!existsSync(join(dir, "bin", bin))) throw new Error(`${build}: archive has no ${bin}`);
  writeFileSync(
    join(dir, "package.json"),
    JSON.stringify(
      {
        name,
        version,
        description: `The serum CLI binary for ${os}-${cpu}. Install @agentskillspro/serum instead.`,
        license: "MIT",
        homepage: wrapperPkg.homepage,
        repository: wrapperPkg.repository,
        os: [os],
        cpu: [cpu],
        files: ["bin"],
      },
      null,
      2,
    ) + "\n",
  );
  cpSync(join(root, "LICENSE"), join(dir, "LICENSE"));
  assembled.push(name);
  console.log(`assembled ${name}@${version}`);
}

const missing = Object.keys(wrapperPkg.optionalDependencies ?? {}).filter((n) => !assembled.includes(n));
if (missing.length && !process.env.SERUM_ALLOW_PARTIAL) {
  throw new Error(`no release archive for: ${missing.join(", ")}`);
}

// Build the wrapper reproducibly: in a scratch copy without the (not yet
// published) platform optionalDependencies, installed from the committed
// build lockfile with `npm ci`.
const buildDir = join(outDir, ".build");
cpSync(wrapperSrc, buildDir, {
  recursive: true,
  filter: (src) => !src.includes("node_modules") && !src.endsWith("/dist"),
});
const buildPkg = { ...wrapperPkg };
delete buildPkg.optionalDependencies;
writeFileSync(join(buildDir, "package.json"), JSON.stringify(buildPkg, null, 2) + "\n");
cpSync(join(wrapperSrc, "package-lock.build.json"), join(buildDir, "package-lock.json"));
execFileSync("npm", ["ci", "--ignore-scripts", "--no-audit", "--no-fund"], { cwd: buildDir, stdio: "inherit" });
execFileSync("npm", ["run", "build"], { cwd: buildDir, stdio: "inherit" });

const wrapperOut = join(outDir, "serum");
mkdirSync(wrapperOut, { recursive: true });
for (const f of ["README.md"]) cpSync(join(wrapperSrc, f), join(wrapperOut, f));
cpSync(join(buildDir, "dist"), join(wrapperOut, "dist"), { recursive: true });
const pkg = { ...wrapperPkg, version };
delete pkg.devDependencies;
delete pkg.scripts;
pkg.optionalDependencies = Object.fromEntries(
  Object.keys(wrapperPkg.optionalDependencies).map((n) => [n, version]),
);
writeFileSync(join(wrapperOut, "package.json"), JSON.stringify(pkg, null, 2) + "\n");
cpSync(join(root, "LICENSE"), join(wrapperOut, "LICENSE"));
rmSync(buildDir, { recursive: true, force: true });
console.log(`assembled ${pkg.name}@${version}`);
