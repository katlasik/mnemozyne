// Whether the services a game needs are up: the start screen keeps the game buttons disabled until they are.

import { useEffect, useState } from "react";

import { fetchStatus, type ServiceStatus } from "./api";

/** How often the status is asked while something is not ready. */
export const STATUS_POLL_MS = 2000;

/** A service the game waits for; `server`: the server itself did not answer. */
export type Waiting = "server" | "llm" | "speech";

/** What the game still waits for, empty when it can start; `null` status: the server did not answer. */
export function waitingFor(status: ServiceStatus | null): Waiting[] {
  if (!status) return ["server"];
  const waiting: Waiting[] = [];
  if (!status.llm) waiting.push("llm");
  if (!status.speech) waiting.push("speech");
  return waiting;
}

/**
 * What the game waits for, asked every `STATUS_POLL_MS` until nothing; `undefined` until the first answer. Once
 * everything is ready it stops asking.
 */
export function useWaiting(): Waiting[] | undefined {
  const [waiting, setWaiting] = useState<Waiting[] | undefined>(undefined);
  const ready = waiting?.length === 0;

  useEffect(() => {
    if (ready) return;
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      let status: ServiceStatus | null = null;
      try {
        status = await fetchStatus(abort.signal);
      } catch (e) {
        if (abort.signal.aborted) return;
        console.error(e);
      }
      const next = waitingFor(status);
      setWaiting(next);
      if (next.length > 0) timer = setTimeout(() => void poll(), STATUS_POLL_MS);
    };
    void poll();
    return () => {
      abort.abort();
      clearTimeout(timer);
    };
  }, [ready]);

  return waiting;
}
