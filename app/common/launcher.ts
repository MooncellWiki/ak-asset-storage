import { client } from "./client";
import type { components, operations } from "./schema";

export type LauncherRelease = components["schemas"]["LauncherRelease"];

export async function fetchLauncherReleases(
  query: operations["list_releases"]["parameters"]["query"],
) {
  const { data, response } = await client.GET("/api/v1/launcher/releases", {
    params: { query },
  });
  if (!data) throw new Error(`无法加载版本列表（HTTP ${response.status}）`);
  return data;
}

export function archivedFilePercent(release: LauncherRelease) {
  const { archivedFiles, totalFiles, readyAt } = release;
  if (!totalFiles) return readyAt ? 100 : 0;
  return Math.floor((archivedFiles / totalFiles) * 10_000) / 100;
}

function releaseKey(release: LauncherRelease) {
  return `${release.region} ${release.packageVersion}`;
}

/** Same-version reissues within one region. */
export function duplicatePackageVersions(releases: LauncherRelease[]) {
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const r of releases) {
    const key = releaseKey(r);
    if (seen.has(key)) duplicates.add(key);
    else seen.add(key);
  }
  return duplicates;
}

/** Readable release label; appends short manifest MD5 only when packageVersion repeats. */
export function formatReleaseLabel(
  release: LauncherRelease,
  duplicates?: Set<string>,
) {
  const key = releaseKey(release);
  const base =
    release.packageVersion === release.gameVersion
      ? key
      : `${key} · ${release.gameVersion}`;
  return duplicates?.has(key)
    ? `${base} (${release.manifestMd5.slice(0, 7)})`
    : base;
}
