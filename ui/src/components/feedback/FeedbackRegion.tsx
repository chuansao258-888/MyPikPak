import { Button } from "../Button";
import { InlineNotice } from "../InlineNotice";
import { useFeedbackState, useOptionalFeedback } from "./FeedbackProvider";
import "./feedback.css";

export interface FeedbackRegionProps {
  id: string;
  className?: string;
}

/**
 * R17 / UIF-04: named inline feedback slot. `kind: "state"`, `"partial"` and
 * `"error"` items render here next to the failing surface; transient success
 * items never enter a region.
 */
// reuse-ignore: UIF R17 region (UIF-04), not an error state
export function FeedbackRegion({ id, className = "" }: FeedbackRegionProps) {
  const { inlineItems, dismissLabel } = useFeedbackState();
  const feedback = useOptionalFeedback();
  const items = inlineItems.filter((item) => item.region === id);
  if (items.length === 0) return null;
  return (
    <div className={`mp-feedback-region ${className}`.trim()} data-feedback-region={id}>
      {items.map((item) => (
        <div key={item.id} className="mp-feedback-region-item" data-feedback-kind={item.kind}>
          <InlineNotice
            tone={item.tone}
            message={item.message}
            onDismiss={feedback && dismissLabel ? () => feedback.dismiss(item.id) : undefined}
            dismissLabel={dismissLabel}
            action={item.action ? (
              <Button variant="secondary" size="sm" onClick={item.action.onClick}>
                {item.action.label}
              </Button>
            ) : undefined}
          />
        </div>
      ))}
    </div>
  );
}
