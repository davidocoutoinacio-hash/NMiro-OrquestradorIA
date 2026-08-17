import { invoke } from "@tauri-apps/api/core";

export interface DirEntry {
  name: string;
  path: string;
  isDir: boolean;
}

export function listDirectory(path: string) {
  return invoke<DirEntry[]>("ide_list_directory", { path });
}

export function readFile(root: string, path: string) {
  return invoke<string>("ide_read_file", { root, path });
}

export function writeFile(root: string, path: string, content: string) {
  return invoke<void>("ide_write_file", { root, path, content });
}

export function readFileBase64(root: string, path: string) {
  return invoke<string>("ide_read_file_base64", { root, path });
}

export function createFile(root: string, path: string) {
  return invoke<void>("ide_create_file", { root, path });
}

export function createDirectory(root: string, path: string) {
  return invoke<void>("ide_create_directory", { root, path });
}

export function renameEntry(root: string, from: string, to: string) {
  return invoke<void>("ide_rename", { root, from, to });
}

export function deleteEntry(root: string, path: string) {
  return invoke<void>("ide_delete", { root, path });
}

export function copyEntry(root: string, from: string, to: string) {
  return invoke<void>("ide_copy", { root, from, to });
}

const IMAGE_EXTENSIONS: Record<string, string> = {
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif",
  svg: "image/svg+xml", webp: "image/webp", bmp: "image/bmp", ico: "image/x-icon",
};

export function imageMimeForPath(path: string): string | undefined {
  const extension = path.split(".").pop()?.toLowerCase() ?? "";
  return IMAGE_EXTENSIONS[extension];
}

const LANGUAGE_BY_EXTENSION: Record<string, string> = {
  ts: "typescript", tsx: "typescript", js: "javascript", jsx: "javascript", mjs: "javascript",
  rs: "rust", py: "python", json: "json", css: "css", scss: "scss", html: "html",
  md: "markdown", yaml: "yaml", yml: "yaml", sh: "shell", bash: "shell", zsh: "shell",
  toml: "ini", sql: "sql", go: "go", java: "java", c: "c", h: "c", cpp: "cpp", hpp: "cpp",
  rb: "ruby", php: "php", swift: "swift", kt: "kotlin", xml: "xml",
};

export function languageForPath(path: string): string {
  const extension = path.split(".").pop()?.toLowerCase() ?? "";
  return LANGUAGE_BY_EXTENSION[extension] ?? "plaintext";
}

export interface CodeServerSession {
  port: number;
  password: string;
  jailed: boolean;
}

export function codeServerInstalled() {
  return invoke<boolean>("codeserver_installed");
}

export interface EmbedBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Sobe (se preciso) e ancora um webview-filho do code-server desta sessão
    sobre `bounds` (pixels lógicos, mesma unidade de `getBoundingClientRect`)
    — já autenticado, o backend cuida do login real. */
export function codeServerEmbedOpen(sessionId: string, root: string, jailed: boolean, bounds: EmbedBounds) {
  return invoke<CodeServerSession>("codeserver_embed_open", { sessionId, root, jailed, ...bounds });
}

/** Reancora um embed já aberto — chamar a cada mudança real de posição/
    tamanho do placeholder (pan/zoom do canvas, arraste, tela cheia). */
export function codeServerEmbedBounds(sessionId: string, bounds: EmbedBounds) {
  return invoke<void>("codeserver_embed_bounds", { sessionId, ...bounds });
}

export function codeServerEmbedSetVisible(sessionId: string, visible: boolean) {
  return invoke<void>("codeserver_embed_set_visible", { sessionId, visible });
}

export function codeServerEmbedClose(sessionId: string) {
  return invoke<void>("codeserver_embed_close", { sessionId });
}
