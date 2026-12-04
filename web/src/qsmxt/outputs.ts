/**
 * A file's role for the file list's badges (and how it overlays), from its name and sidecar: a
 * loose reading, for uploads as for anything else. What QSMxT's own outputs are (kind, label,
 * units) comes from QSMxT (`results.get`, run events), never from here.
 */
import type { Vfs } from "./vfs.ts";

/** A file's role in a few words, for its badge ("phase", "mask", "χ map"), from its name. */
function roleOfName(path: string): string | undefined {
  // QSMxT's outputs (what they are comes from QSMxT, results.get) and uploads alike: by name.
  const name = path.split("/").pop()!.replace(/\.nii(\.gz)?$/i, "");
  if (/Chimap|_chi\b|^chi|qsm$/i.test(name)) return "χ map";
  if (/mask/i.test(name)) return "mask";
  if (/R2starmap/i.test(name)) return "R2* map";
  if (/T2starmap/i.test(name)) return "T2* map";
  if (/R2primemap/i.test(name)) return "R2′ map";
  if (/R2map/i.test(name)) return "R2 map";
  if (/swi/i.test(name)) return "SWI";
  if (/dseg|aseg|seg$/i.test(name)) return "segmentation";
  if (/fieldmap|field|ppm|B0|tissue|localfield/i.test(name)) return "field";
  if (/part-phase|_ph(ase)?\b|phase/i.test(name)) return "phase";
  if (/part-mag|_mag\b|magnitude/i.test(name)) return "magnitude";
  return undefined;
}

/** A NIfTI file's role, from its name and its sidecar: "phase · TE 5 ms", "mask", "χ map"… */
export function niftiRole(vfs: Vfs, path: string): string | undefined {
  let role = roleOfName(path);
  const sidecar = vfs.lookup(path.replace(/\.nii(\.gz)?$/i, ".json"));
  let echo = "";
  if (sidecar?.kind === "file" && sidecar.size < 1 << 20) {
    try {
      const json = JSON.parse(new TextDecoder().decode(sidecar.data.subarray(0, sidecar.size))) as Record<string, unknown>;
      const type = Array.isArray(json.ImageType) ? json.ImageType.map(String) : [];
      if (!role && type.some((t) => t === "P" || t === "PHASE")) role = "phase";
      if (!role && type.some((t) => t === "M" || t === "MAGNITUDE")) role = "magnitude";
      if (typeof json.EchoTime === "number" && (role === "phase" || role === "magnitude")) echo = ` · TE ${+(json.EchoTime * 1000).toFixed(1)} ms`;
    } catch {}
  }
  return role ? role + echo : undefined;
}

/** How a file overlays best (`layerStyle`'s kind): a mask, a χ map, or anything else (undefined). */
export function overlayKind(path: string): "mask" | "chi" | undefined {
  const role = roleOfName(path);
  return role === "mask" ? "mask" : role === "χ map" ? "chi" : undefined;
}
