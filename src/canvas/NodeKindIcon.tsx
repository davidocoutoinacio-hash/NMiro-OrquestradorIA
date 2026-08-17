import { Bot, Braces, CircleStop, Code2, Combine, Eye, FileText, Folder, GitBranch, MessageSquareText, Shield, TerminalSquare, UserRound } from "lucide-react";
import type { NodeKind } from "./AgentNode";

export function NodeKindIcon({ kind, size = 16 }: { kind: NodeKind; size?: number }) {
  const props = { "aria-hidden": true, size, strokeWidth: 2 } as const;
  switch (kind) {
    case "agent": return <Bot {...props} />;
    case "identity": return <UserRound {...props} />;
    case "prompt": return <MessageSquareText {...props} />;
    case "condition": return <GitBranch {...props} />;
    case "rule": return <Shield {...props} />;
    case "artifact": return <FileText {...props} />;
    case "context": return <Braces {...props} />;
    case "supervisor": return <Eye {...props} />;
    case "gate": return <CircleStop {...props} />;
    case "command": return <TerminalSquare {...props} />;
    case "folder": return <Folder {...props} />;
    case "unifier": return <Combine {...props} />;
    case "ide": return <Code2 {...props} />;
  }
}
