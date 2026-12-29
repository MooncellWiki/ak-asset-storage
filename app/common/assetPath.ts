import type { components } from "./schema";

export type Region = components["schemas"]["LauncherRegion"];

export const REGIONS = [
  { value: "CN", label: "国服（CN）" },
  { value: "TW", label: "台服（TW）" },
  { value: "JP", label: "日服（JP）" },
  { value: "KR", label: "韩服（KR）" },
  { value: "EN", label: "英文服（EN）" },
] satisfies { value: Region; label: string }[];

export const LATEST = "latest";

/** Only non-CN regions have a directory between gamedata and the version. */
export function regionDir(region: Region) {
  return region === "CN" ? "gamedata" : `gamedata/${region}`;
}

export function gamedataPath(region: Region, version = LATEST, relative = "") {
  const root = `${regionDir(region)}/${version}`;
  return relative ? `${root}/${relative}` : root;
}

/** Directories below gamedata include both CN versions and other regions. */
export function gamedataVersions(dirs: string[]) {
  return dirs
    .filter((name) => name !== LATEST && !REGIONS.some((r) => r.value === name))
    .sort()
    .reverse();
}

/** Directory tree root and the part that stays fixed when changing versions. */
export function parseAssetPath(path: string) {
  const [area, first, second] = path.split("/", 3);
  if (area !== "gamedata")
    return { root: "raw", relative: area === "raw" ? path.slice(4) : "" };

  const region = REGIONS.find((r) => r.value === first)?.value ?? "CN";
  const version = (region === "CN" ? first : second) || LATEST;
  const root = gamedataPath(region, version);
  return { region, version, root, relative: path.slice(root.length + 1) };
}
