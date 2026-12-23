import { readFile } from "node:fs/promises";

const [, , format, referencePath, payloadPath] = process.argv;
const bundleType = { deb: "DEB", nsis: "NSS" }[format];
if (!bundleType || !referencePath || !payloadPath) {
  throw new Error("Usage: node scripts/verify-tauri-package-payload.mjs deb|nsis REFERENCE PAYLOAD");
}

const [reference, payload] = await Promise.all([readFile(referencePath), readFile(payloadPath)]);
const prefix = "__TAURI_BUNDLE_TYPE_VAR_";
const unbundled = Buffer.from(prefix + "UNK");
const bundled = Buffer.from(prefix + bundleType);
const offset = reference.indexOf(unbundled);
if (offset < 0 || reference.indexOf(unbundled, offset + 1) !== -1) {
  throw new Error("Expected exactly one unbundled Tauri marker in the release executable");
}
bundled.copy(reference, offset);
if (!reference.equals(payload)) {
  throw new Error("Package executable differs outside the expected Tauri bundle marker");
}
console.log("Package executable matches the release build with the expected Tauri bundle marker");
