import { PageState, StateBlock, type StateBlockProps } from "./states/PageState";

export type EmptyStateProps = StateBlockProps;

export function EmptyState(props: EmptyStateProps) {
  return <PageState><StateBlock {...props} /></PageState>;
}
