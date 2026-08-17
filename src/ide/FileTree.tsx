import { useEffect, useState } from "react";
import { listDirectory, type DirEntry } from "./api";
import { ContextMenu, type ContextMenuItem } from "./ContextMenu";

export interface FileClipboard {
  path: string;
  isDir: boolean;
  mode: "copy" | "cut";
}

interface TreeFileOps {
  onCreateFile: (parentDir: string) => void;
  onCreateDirectory: (parentDir: string) => void;
  onRename: (path: string, isDir: boolean) => void;
  onDelete: (path: string, isDir: boolean) => void;
  onCopy: (path: string, isDir: boolean) => void;
  onCut: (path: string, isDir: boolean) => void;
  onPaste: (targetDir: string) => void;
  clipboard?: FileClipboard;
}

interface FileTreeNodeProps extends TreeFileOps {
  entry: DirEntry;
  depth: number;
  selectedPath?: string;
  onSelectFile: (path: string) => void;
  refreshToken: number;
}

function FileTreeNode({ entry, depth, selectedPath, onSelectFile, refreshToken, ...ops }: FileTreeNodeProps) {
  const [expanded, setExpanded] = useState(false);
  const [children, setChildren] = useState<DirEntry[]>();
  const [loadError, setLoadError] = useState<string>();
  const [menu, setMenu] = useState<{ x: number; y: number }>();

  const load = async () => {
    try {
      setChildren(await listDirectory(entry.path));
    } catch (error) {
      setLoadError(String(error instanceof Error ? error.message : error));
    }
  };

  useEffect(() => {
    // Só recarrega se já estava expandido — evita buscar pastas que o
    // usuário nunca abriu a cada operação de arquivo em qualquer lugar da
    // árvore.
    if (expanded) void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refreshToken]);

  const toggle = async () => {
    if (!entry.isDir) { onSelectFile(entry.path); return; }
    if (!expanded && children === undefined) await load();
    setExpanded((value) => !value);
  };

  const items: ContextMenuItem[] = entry.isDir
    ? [
        { label: "Novo arquivo", onSelect: () => ops.onCreateFile(entry.path) },
        { label: "Nova pasta", onSelect: () => ops.onCreateDirectory(entry.path) },
        { label: "Colar", onSelect: () => ops.onPaste(entry.path), disabled: !ops.clipboard },
        { label: "Copiar", onSelect: () => ops.onCopy(entry.path, true) },
        { label: "Recortar", onSelect: () => ops.onCut(entry.path, true) },
        { label: "Renomear", onSelect: () => ops.onRename(entry.path, true) },
        { label: "Excluir", onSelect: () => ops.onDelete(entry.path, true), danger: true },
      ]
    : [
        { label: "Copiar", onSelect: () => ops.onCopy(entry.path, false) },
        { label: "Recortar", onSelect: () => ops.onCut(entry.path, false) },
        { label: "Renomear", onSelect: () => ops.onRename(entry.path, false) },
        { label: "Excluir", onSelect: () => ops.onDelete(entry.path, false), danger: true },
      ];

  return (
    <div className="ide-tree-node">
      <button
        className="ide-tree-row"
        data-active={selectedPath === entry.path}
        data-cut={ops.clipboard?.mode === "cut" && ops.clipboard.path === entry.path}
        style={{ paddingLeft: 10 + depth * 14 }}
        onClick={() => void toggle()}
        onContextMenu={(event) => { event.preventDefault(); setMenu({ x: event.clientX, y: event.clientY }); }}
      >
        <span className="ide-tree-icon">{entry.isDir ? (expanded ? "▾" : "▸") : "·"}</span>{entry.name}
      </button>
      {menu && <ContextMenu x={menu.x} y={menu.y} items={items} onClose={() => setMenu(undefined)} />}
      {expanded && loadError && <p className="ide-tree-error" style={{ paddingLeft: 24 + depth * 14 }}>{loadError}</p>}
      {expanded && children?.map((child) => (
        <FileTreeNode key={child.path} entry={child} depth={depth + 1} selectedPath={selectedPath} onSelectFile={onSelectFile} refreshToken={refreshToken} {...ops} />
      ))}
    </div>
  );
}

interface FileTreeProps extends TreeFileOps {
  root: string;
  selectedPath?: string;
  onSelectFile: (path: string) => void;
  refreshToken: number;
}

export function FileTree({ root, selectedPath, onSelectFile, refreshToken, ...ops }: FileTreeProps) {
  const [entries, setEntries] = useState<DirEntry[]>();
  const [error, setError] = useState<string>();
  const [menu, setMenu] = useState<{ x: number; y: number }>();

  useEffect(() => {
    listDirectory(root).then(setEntries).catch((loadError) => setError(String(loadError instanceof Error ? loadError.message : loadError)));
  }, [root, refreshToken]);

  if (error) return <p className="ide-tree-error">{error}</p>;
  if (!entries) return <p className="ide-tree-loading">Carregando…</p>;

  const rootItems: ContextMenuItem[] = [
    { label: "Novo arquivo", onSelect: () => ops.onCreateFile(root) },
    { label: "Nova pasta", onSelect: () => ops.onCreateDirectory(root) },
    { label: "Colar", onSelect: () => ops.onPaste(root), disabled: !ops.clipboard },
  ];

  return (
    <div className="ide-file-tree" onContextMenu={(event) => { if (event.target === event.currentTarget) { event.preventDefault(); setMenu({ x: event.clientX, y: event.clientY }); } }}>
      {entries.map((entry) => <FileTreeNode key={entry.path} entry={entry} depth={0} selectedPath={selectedPath} onSelectFile={onSelectFile} refreshToken={refreshToken} {...ops} />)}
      {menu && <ContextMenu x={menu.x} y={menu.y} items={rootItems} onClose={() => setMenu(undefined)} />}
    </div>
  );
}
