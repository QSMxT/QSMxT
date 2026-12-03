/** The workspace's entries as the explorer lists them, and file sizes as people read them. */

export interface Entry {
  name: string;
  path: string;
  dir: boolean;
  size?: number;
  /** A folder from this computer, mounted at the workspace root. */
  mounted?: boolean;
}

/** What the explorer needs of the workspace (/data): paths relative to it, without a leading slash. */
export interface WorkspaceFiles {
  list(path: string): Promise<Entry[]>;
  read(path: string): Promise<Uint8Array>;
  write(path: string, bytes: Uint8Array): Promise<void>;
  remove(path: string): Promise<void>;
  rename(from: string, to: string): Promise<void>;
  unique(dir: string, name: string): Promise<string>;
  mkdir(path: string): Promise<void>;
  exists(path: string): Promise<boolean>;
}

export function formatSize(bytes: number | undefined): string {
  if (bytes === undefined) return "";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`;
}
