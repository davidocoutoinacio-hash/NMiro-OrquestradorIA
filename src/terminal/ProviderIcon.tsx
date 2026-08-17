import Claude from "@lobehub/icons/es/Claude/components/Mono";
import Gemini from "@lobehub/icons/es/Gemini/components/Mono";
import Grok from "@lobehub/icons/es/Grok/components/Mono";
import Kimi from "@lobehub/icons/es/Kimi/components/Mono";
import OpenAI from "@lobehub/icons/es/OpenAI/components/Mono";
import Zhipu from "@lobehub/icons/es/Zhipu/components/Mono";
import DeepSeek from "@lobehub/icons/es/DeepSeek/components/Mono";
import type { Provider } from "./api";

interface ProviderIconProps {
  provider: Provider;
  size?: number;
}

export function ProviderIcon({ provider, size = 18 }: ProviderIconProps) {
  const common = { "aria-hidden": true, height: size, width: size } as const;

  switch (provider) {
    case "codex":
      return <OpenAI {...common} />;
    case "claude":
      return <Claude {...common} />;
    case "gemini":
      return <Gemini {...common} />;
    case "aider":
      return <span className="provider-icon-fallback" aria-hidden="true">Ai</span>;
    case "grok":
      return <Grok {...common} />;
    case "kimi":
      return <Kimi {...common} />;
    case "glm":
      return <Zhipu {...common} />;
    case "deepseek":
      return <DeepSeek {...common} />;
    case "opencode":
      return <span className="provider-icon-fallback" aria-hidden="true">OC</span>;
    case "shell":
      return <span className="provider-icon-fallback" aria-hidden="true">&gt;_</span>;
  }
}
