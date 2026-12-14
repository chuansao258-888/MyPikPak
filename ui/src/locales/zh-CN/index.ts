import { account } from "./account";
import { archive } from "./archive";
import { batchRename } from "./batchRename";
import { bubble } from "./bubble";
import { clipboard } from "./clipboard";
import { cloud } from "./cloud";
import { collections } from "./collections";
import { duplicates } from "./duplicates";
import {
  brandName,
  common,
  errors,
  folderKindLabel,
  resolveMessage,
  unknownMeta,
} from "./common";
import { files } from "./files";
import { history } from "./history";
import { login } from "./login";
import { library } from "./library";
import { logout } from "./logout";
import { player } from "./player";
import { search } from "./search";
import { settings } from "./settings";
import { shell } from "./shell";
import { transfers } from "./transfers";
import { trash } from "./trash";
import { uploads } from "./uploads";
import { viewer } from "./viewer";
import { window } from "./window";

export const zhCN = {
  uploads,
  cloud,
  archive,
  batchRename,
  bubble,
  clipboard,
  collections,
  duplicates,
  brandName,
  unknownMeta,
  folderKindLabel,
  common,
  login,
  library,
  shell,
  search,
  settings,
  account,
  logout,
  files,
  history,
  trash,
  transfers,
  errors,
  player,
  viewer,
  window,
} as const;

export { resolveMessage };
