// Copies a wasm module without its custom sections (the name section is a quarter of qsmxt.wasm).
// Usage: node scripts/strip-wasm.mjs IN.wasm OUT.wasm
import { readFileSync, writeFileSync } from "node:fs";

const [input, output] = process.argv.slice(2);
if (!input || !output) {
  console.error("usage: node scripts/strip-wasm.mjs IN.wasm OUT.wasm");
  process.exit(2);
}
const bytes = readFileSync(input);
if (bytes.readUInt32LE(0) !== 0x6d736100) throw new Error(`${input} is not a wasm module`);
const kept = [bytes.subarray(0, 8)];
let at = 8;
let dropped = 0;
while (at < bytes.length) {
  const start = at;
  const id = bytes[at++];
  let size = 0;
  for (let shift = 0; ; shift += 7) {
    const byte = bytes[at++];
    size += (byte & 0x7f) * 2 ** shift;
    if (!(byte & 0x80)) break;
  }
  at += size;
  if (id === 0) dropped += at - start;
  else kept.push(bytes.subarray(start, at));
}
writeFileSync(output, Buffer.concat(kept));
console.log(`${output}: ${((bytes.length - dropped) / 1e6).toFixed(1)} MB (dropped ${(dropped / 1e6).toFixed(1)} MB of custom sections)`);
