export interface PublicQuestion {
  id: string;
  question: string;
}

export interface AnswerResult {
  transcript: string;
  correct: boolean;
  expected: string;
  /** Why the answer is wrong; only on wrong answers, and absent if the judge could not explain. */
  explanation?: string;
}

export async function fetchQuestions(): Promise<PublicQuestion[]> {
  const res = await fetch("/api/questions");
  if (!res.ok) throw new Error(`questions failed: ${res.status}`);
  return res.json();
}

/** Wakes the speech-to-text and judge workers; resolves once both are ready (a cold start can take minutes). */
export async function warmUp(): Promise<void> {
  // each request waits up to ~20 s on the server and answers 202 while a worker is still starting
  for (;;) {
    const res = await fetch("/api/warm-up", { method: "POST" });
    if (res.status === 202) continue;
    if (!res.ok) throw new Error(`warm-up failed: ${res.status}`);
    return;
  }
}

/** Dev tool: "something went wrong" with an answer; the server saves it to its inbox folder. */
export interface AnswerReport {
  question_id: string;
  transcript?: string;
  /** null: judging failed. */
  correct: boolean | null;
  explanation?: string;
  note: string;
  /** The recording as sent to /api/answer: mono f32 PCM at 16 kHz. */
  audio: number[];
}

export async function sendReport(report: AnswerReport): Promise<void> {
  const res = await fetch("/api/reports", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(report),
  });
  if (!res.ok) throw new Error(`report failed: ${res.status}`);
}

/** `audio`: mono f32 PCM at 16 kHz. */
export async function submitAnswer(id: string, audio: Float32Array<ArrayBuffer>): Promise<AnswerResult> {
  const res = await fetch(`/api/answer/${encodeURIComponent(id)}`, {
    method: "POST",
    headers: { "Content-Type": "application/octet-stream" },
    body: audio,
  });
  if (!res.ok) throw new Error(`answer failed: ${res.status}`);
  return res.json();
}
