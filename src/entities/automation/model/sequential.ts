import { invoke } from "../../../shared/api/invoke";

export type SequentialFailurePolicy = "continue" | "pause";

export type SequentialConfig = (
  | { start: number; end: number; profile_ids?: never }
  | { start?: never; end?: never; profile_ids: string[] }
) & {
  url: string;
  wait_seconds: number;
  start_timeout_seconds?: number;
  navigation_timeout_seconds?: number;
  on_failure?: SequentialFailurePolicy;
};

export type SequentialRecord = {
  name: string;
  status: "completed" | "failed" | "cancelled";
  error?: string | null;
  content_bytes?: number;
};

export type SequentialState = {
  running: boolean;
  phase: string;
  current?: string | null;
  current_id?: string | null;
  total: number;
  completed: number;
  failed: number;
  retryable_failed: number;
  results: SequentialRecord[];
  error?: string | null;
  archived?: boolean;
  history_save_failed?: boolean;
};

export const sequentialStart = (config: SequentialConfig) =>
  invoke<void>("sequential_start", { config });
export const sequentialRetryFailed = () => invoke<void>("sequential_retry_failed");
export const sequentialResume = () => invoke<void>("sequential_resume");
export const sequentialStatus = (includeHistory = false) =>
  invoke<SequentialState>("sequential_status", { includeHistory });
export const sequentialStop = () => invoke<void>("sequential_stop");
