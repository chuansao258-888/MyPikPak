import { archive } from "./archive";
import { bubble } from "./bubble";
import { cloud } from "./cloud";
import {
  brandName,
  errors,
  folderKindLabel,
  languageLabel,
  resolveMessage,
  unknownMeta,
} from "./common";
import { files } from "./files";
import { login } from "./login";
import { logout } from "./logout";
import { search } from "./search";
import { shell } from "./shell";
import { transfers } from "./transfers";
import { trash } from "./trash";
import { uploads } from "./uploads";

export const zhCN = {
  uploads,
  cloud,
  archive,
  bubble,
  brandName,
  languageLabel,
  unknownMeta,
  folderKindLabel,
  login,
  shell,
  search,
  logout,
  files,
  trash,
  transfers,
  errors,
} as const;

export { resolveMessage };
