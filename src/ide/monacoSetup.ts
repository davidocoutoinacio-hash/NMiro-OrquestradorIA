// Configura o Monaco pra rodar 100% local — sem isso, `@monaco-editor/react`
// tenta baixar o editor de um CDN (jsdelivr) via <script>, bloqueado pela
// CSP restritiva do app (`script-src 'self'`, ver `tauri.conf.json`).
// `loader.config({ monaco })` troca o carregamento por CDN pelo pacote npm
// já instalado, empacotado normalmente pelo Vite. Os workers usam a sintaxe
// nativa `?worker` do Vite (sem plugin extra) — `worker-src 'self' blob:`
// foi adicionado à CSP especificamente pra isso.
import * as monaco from "monaco-editor";
import { loader } from "@monaco-editor/react";
// Caminho SEM o prefixo `esm/vs/`: o `package.json` do monaco-editor define
// `"exports": { "./*": "./esm/vs/*.js" }` — o pacote já insere `esm/vs/`
// sozinho, então o especificador de import é só o que vem DEPOIS disso no
// caminho real em disco (`esm/vs/editor/editor.worker.js` → importa
// `monaco-editor/editor/editor.worker`). `tsc` não pega esse erro (só
// confere contra os arquivos existentes, não contra o mapa de `exports`) —
// só o Rollup do build de verdade acusa.
//
// Só o worker base (`editor.worker`) — os workers por linguagem (json/css/
// html/typescript) trazem o language *service* completo (o de TypeScript
// sozinho embute o compilador inteiro) e o bundling deles estourou a
// memória do processo de build nesta máquina. Sem eles, syntax highlighting
// via Monarch (tokenizador embutido no core, independente dos workers)
// continua funcionando pra todas as linguagens — só fica sem
// autocomplete/diagnóstico semântico, fora do escopo desta primeira
// versão ("editor de verdade com highlighting", não um language server).
import EditorWorker from "monaco-editor/editor/editor.worker?worker";

let configured = false;

export function ensureMonacoConfigured() {
  if (configured) return;
  configured = true;
  self.MonacoEnvironment = {
    getWorker() {
      return new EditorWorker();
    },
  };
  loader.config({ monaco });
}
