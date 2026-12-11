import { EmptyState, PageHeader } from "../../components";

/** Main-bundle fallbacks for lazy page chunks. */
export function PageShell({ title }: { title: string }) {
  return <div className="mp-page-shell" data-page-shell={title} style={{ display: "flex", flexDirection: "column", flex: "1 1 auto", minHeight: 0 }}>
    <PageHeader title={title} />
    <EmptyState icon="clock" title="正在加载…" description="" />
  </div>;
}
