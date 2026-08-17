import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface SystemStatus {
  core: "ready";
  database: "ready";
  journalMode: string;
  eventCount: number;
  workspaceDir: string;
}

export interface EventEnvelope {
  eventId: string;
  runId: string | null;
  sequence: number;
  kind: string;
  payload: unknown;
  occurredAt: string;
}

export const isDesktop = () => "__TAURI_INTERNALS__" in window;

let connection: Promise<SystemStatus | null> | undefined;

export async function connectCore(): Promise<SystemStatus | null> {
  if (!isDesktop()) return null;
  connection ??= (async () => {
    await invoke<EventEnvelope>("record_ui_ready");
    return invoke<SystemStatus>("get_system_status");
  })();
  return connection;
}

export function subscribeCoreEvents(
  onEvent: (event: EventEnvelope) => void,
): Promise<UnlistenFn> {
  return listen<EventEnvelope>("orq://event", ({ payload }) => onEvent(payload));
}
