import { useState } from "react";
import { NO_OPENED_ROWS } from "../../../src/features/library/hooks/useOpenedRows";
import { useOpenedWork } from "../../../src/features/library/hooks/useOpenedWork";

type Options = Omit<Parameters<typeof useOpenedWork>[0], "openedRows" | "setOpenedRows" | "reads"> & { reads?: number };

/** The hook with the rows of the opened works, which the page keeps for it. A case that reads the list again counts `reads`. */
export function useOpenedWorkHost({ reads = 0, ...options }: Options) {
  const [openedRows, setOpenedRows] = useState(NO_OPENED_ROWS);
  return useOpenedWork({ ...options, reads, openedRows, setOpenedRows });
}
