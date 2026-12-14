export interface PublicQuestion {
  id: string;
  question: string;
}

export interface AnswerResult {
  transcript: string;
  correct: boolean;
  expected: string;
}

export async function fetchQuestions(): Promise<PublicQuestion[]> {
  const res = await fetch("/api/questions");
  if (!res.ok) throw new Error(`questions failed: ${res.status}`);
  return res.json();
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
