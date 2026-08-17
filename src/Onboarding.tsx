import { useState } from "react";

const STORAGE_KEY = "orq.onboarding.seen";

export function hasSeenOnboarding() {
  try {
    return window.localStorage.getItem(STORAGE_KEY) === "1";
  } catch {
    return true;
  }
}

function markOnboardingSeen() {
  try {
    window.localStorage.setItem(STORAGE_KEY, "1");
  } catch {
    // localStorage indisponível (ex.: modo privado): sem persistência,
    // reaparece na próxima sessão — degrada bem, não quebra o app.
  }
}

interface OnboardingProps {
  onClose: () => void;
}

const steps = [
  {
    title: "Um canvas infinito para agentes reais",
    body: "Cada componente que você adiciona vive livremente no espaço — sem limite de zoom ou posição. O Orquestrador roda CLIs de IA de verdade (Claude, Codex, Gemini e outros) em terminais isolados, não chama nenhuma API diretamente.",
  },
  {
    title: "Monte o fluxo",
    body: "Clique “+ Componente” (ou ⌘/Ctrl K) para adicionar um Agente e um Prompt. Arraste de um ponto de conexão a outro para ligá-los — a linha aparece pontilhada (contexto) por padrão; conexões de Prompt para Agente viram execução automaticamente.",
  },
  {
    title: "Rode e acompanhe",
    body: "Inicie o terminal do agente, depois clique “Executar” para disparar o fluxo. O ícone minimizado mostra o status ao vivo (⚙ trabalhando, ? aguardando, … terminou) e o botão de tela cheia preserva a mesma sessão.",
  },
  {
    title: "Revise depois",
    body: "O botão “Histórico” no topo guarda cada passo com diff, transcript e veredito do supervisor — e permite reverter o workspace para qualquer snapshot anterior. Nada se perde.",
  },
];

/** Onboarding de 60 segundos (8.x): mostrado uma vez, ao primeiro uso —
    persistido em localStorage, não no core (é puramente um estado de UI do
    dispositivo, não do fluxo). Reaparece via "?" > topo se o usuário quiser
    rever, mesmo padrão de descoberta do `ShortcutsHelp`. */
export function Onboarding({ onClose }: OnboardingProps) {
  const [index, setIndex] = useState(0);
  const step = steps[index];
  const isLast = index === steps.length - 1;

  const finish = () => {
    markOnboardingSeen();
    onClose();
  };

  return (
    <div className="onboarding-backdrop">
      <section className="onboarding-panel" role="dialog" aria-modal="true" aria-label="Boas-vindas ao Orquestrador IA">
        <button className="onboarding-skip" onClick={finish}>Pular</button>
        <div className="onboarding-progress">{steps.map((_, dotIndex) => <span key={dotIndex} data-active={dotIndex === index} />)}</div>
        <h2>{step.title}</h2>
        <p>{step.body}</p>
        <div className="onboarding-actions">
          {index > 0 && <button className="onboarding-back" onClick={() => setIndex((value) => value - 1)}>Voltar</button>}
          <button className="onboarding-next" onClick={() => { if (isLast) finish(); else setIndex((value) => value + 1); }}>{isLast ? "Começar" : "Próximo"}</button>
        </div>
      </section>
    </div>
  );
}
