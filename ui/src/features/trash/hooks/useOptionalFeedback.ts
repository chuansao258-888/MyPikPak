import { useFeedback, type FeedbackActions } from "../../../components";

/** Shared FeedbackProvider actions when mounted; isolated unit renders fall back to the caller's publisher. */
export function useOptionalFeedback(): FeedbackActions | null {
  try {
    return useFeedback();
  } catch {
    return null;
  }
}
