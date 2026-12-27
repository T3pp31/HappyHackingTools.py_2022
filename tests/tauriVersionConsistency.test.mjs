import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const PACKAGE_JSON_PATH = resolve(import.meta.dirname, "..", "package.json");
const CARGO_LOCK_PATH = resolve(import.meta.dirname, "..", "src-tauri", "Cargo.lock");

const packageJson = JSON.parse(readFileSync(PACKAGE_JSON_PATH, "utf-8"));
const cargoLock = readFileSync(CARGO_LOCK_PATH, "utf-8");

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function versionFromRange(range) {
  const match = range.match(/\d+\.\d+\.\d+/);
  assert.ok(match, `semver version is included in ${range}`);
  return match[0];
}

function majorMinor(version) {
  return version.split(".").slice(0, 2).join(".");
}

function cargoPackageVersion(packageName) {
  const pattern = new RegExp(
    `\\[\\[package\\]\\]\\nname = "${escapeRegExp(packageName)}"\\nversion = "([^"]+)"`,
  );
  const match = cargoLock.match(pattern);
  assert.ok(match, `${packageName} exists in Cargo.lock`);
  return match[1];
}

describe("Tauri version consistency", () => {
  const expectations = [
    ["@tauri-apps/api", "tauri", "dependencies"],
    ["@tauri-apps/cli", "tauri", "devDependencies"],
    ["@tauri-apps/plugin-dialog", "tauri-plugin-dialog", "dependencies"],
    ["@tauri-apps/plugin-shell", "tauri-plugin-shell", "dependencies"],
  ];

  for (const [npmPackage, cargoPackage, section] of expectations) {
    it(`${npmPackage} と ${cargoPackage} の major/minor が一致すること`, () => {
      const range = packageJson[section][npmPackage];
      assert.ok(range, `${npmPackage} exists in ${section}`);
      assert.match(range, /^~/, `${npmPackage} uses a tilde range`);

      assert.equal(
        majorMinor(versionFromRange(range)),
        majorMinor(cargoPackageVersion(cargoPackage)),
      );
    });
  }
});
