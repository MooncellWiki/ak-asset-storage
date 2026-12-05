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

/** Package versions that appear more than once (e.g. a same-version reissue). */
export function duplicatePackageVersions(releases: LauncherRelease[]) {
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const r of releases) {
    if (seen.has(r.packageVersion)) duplicates.add(r.packageVersion);
    else seen.add(r.packageVersion);
  }
  return duplicates;
}

/** Readable release label; appends short manifest MD5 only when packageVersion repeats. */
export function formatReleaseLabel(
  release: LauncherRelease,
  duplicates?: Set<string>,
) {
  const base = `${release.packageVersion} · ${release.gameVersion}`;
  return duplicates?.has(release.packageVersion)
    ? `${base} (${release.manifestMd5.slice(0, 7)})`
    : base;
}
