declare module "*/dcm2niix.jpeg.js" {
  interface EmscriptenFs {
    mkdir(path: string): void;
    writeFile(path: string, data: Uint8Array): void;
    readFile(path: string): Uint8Array;
    readdir(path: string): string[];
  }
  interface Dcm2niixModule {
    FS: EmscriptenFs;
    callMain(args: string[]): number;
  }
  const Module: (options: Record<string, unknown>) => Promise<Dcm2niixModule>;
  export default Module;
}
