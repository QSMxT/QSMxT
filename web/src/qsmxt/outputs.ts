/**
 * What a NIfTI file is, from its name: one classifier for the page. QSMxT's own outputs are named
 * as `qsmxt run` names them in its events (kind, name, units); other files (uploads) get a looser
 * reading of their names, and their sidecars, for the file list's badges.
 */
import type { Vfs } from "./vfs.ts";

/** What an output file is, from its name: its kind, name and units (`qsmxt run`'s wording). */
export function describe(path: string, step: string): { kind: string; label: string; units: string | null } {
  const name = path.split("/").pop()!.replace(/\.nii(\.gz)?$/i, "");
  const is = (re: RegExp) => re.test(name);
  if (is(/_desc-unreferenced_Chimap$/)) return { kind: "chi", label: "Unreferenced susceptibility", units: "ppm" };
  if (is(/_Chimap$/)) return { kind: "chi", label: "Susceptibility", units: "ppm" };
  if (is(/_desc-qsm_mask$/)) return { kind: "mask", label: "Susceptibility support", units: null };
  if (is(/_desc-field_mask$/)) return { kind: "mask", label: "Field mask", units: null };
  if (is(/_bgmask$/)) return { kind: "mask", label: "Local field mask", units: null };
  if (is(/_mask$/)) return { kind: "mask", label: step === "mask" ? "Brain mask" : "Mask", units: null };
  if (is(/_desc-totalppm_fieldmap$/)) return { kind: "field", label: "Total field", units: "ppm" };
  if (is(/_fieldmap$/)) return { kind: "field", label: "Total field", units: "Hz" };
  if (is(/_localfield$/)) return { kind: "field", label: "Local field", units: "ppm" };
  if (is(/_desc-total_magnitude$/)) return { kind: "magnitude", label: "Field map magnitude", units: null };
  if (is(/_T2starw$/)) return { kind: "magnitude", label: "Combined magnitude", units: null };
  if (is(/_part-phase/)) return { kind: "phase", label: "Phase", units: "rad" };
  if (is(/_part-mag/)) return { kind: "magnitude", label: step === "inhomog" ? "Inhomogeneity-corrected magnitude" : "Magnitude", units: null };
  if (is(/_R2starmap$/)) return { kind: "relaxometry", label: "R2* map", units: "Hz" };
  if (is(/_T2starmap$/)) return { kind: "relaxometry", label: "T2* map", units: "s" };
  if (is(/_swi$/i)) return { kind: "swi", label: "SWI", units: null };
  if (is(/_dseg$/)) return { kind: "segmentation", label: "Segmentation", units: null };
  const suffix = name.split("_").pop() ?? name;
  return { kind: "other", label: suffix.replace(/^desc-/, ""), units: null };
}

/** A file's role in a few words, for its badge ("phase", "mask", "χ map"), from its name. */
function roleOfName(path: string): string | undefined {
  const known = describe(path, "");
  const words: Record<string, string> = { chi: "χ map", mask: "mask", phase: "phase", magnitude: "magnitude", field: "field", swi: "SWI", segmentation: "segmentation" };
  if (known.kind === "relaxometry") return known.label;
  if (words[known.kind]) return words[known.kind];
  // Not named as QSMxT names its outputs: a looser reading.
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
