import { client } from "./client";
import type { components } from "./schema";

export type Bundle = components["schemas"]["BundleDetails"];
/** `same`: on both sides with the same content, listed only on request. */
export type ChangeKind = "add" | "chg" | "mov" | "rem" | "same";

export type Change = { path: string } & (
  | { kind: "add"; old?: never; new: Bundle }
  | { kind: "rem"; old: Bundle; new?: never }
  | { kind: "chg" | "mov" | "same"; old: Bundle; new: Bundle }
);

export const KIND_LETTER: Record<ChangeKind, string> = {
  add: "A",
  chg: "M",
  mov: "R",
  rem: "D",
  same: "=",
};
export const KIND_LABEL: Record<ChangeKind, string> = {
  add: "新增",
  chg: "修改",
  mov: "移动",
  rem: "删除",
  same: "未变更",
};

/** Bundle lists of recently viewed versions (each is ~15k rows / 3 MB). */
const cache = new Map<number, Promise<Bundle[]>>();
const CACHE_SIZE = 4;

export function loadVersionBundles(id: number): Promise<Bundle[]> {
  const hit = cache.get(id);
  if (hit) {
    cache.delete(id);
    cache.set(id, hit);
    return hit;
  }
  const request = client
    .GET("/api/v1/version/{id}/files", { params: { path: { id } } })
    .then(({ data }) => {
      if (!data) throw new Error(`bundle list of version ${id} unavailable`);
      return data;
    });
  request.catch(() => cache.delete(id));
  cache.set(id, request);
  if (cache.size > CACHE_SIZE) cache.delete(cache.keys().next().value!);
  return request;
}

function uniqueByHash(bundles: Iterable<Bundle>) {
  const unique = new Map<string, Bundle | null>();
  for (const bundle of bundles)
    unique.set(bundle.fileHash, unique.has(bundle.fileHash) ? null : bundle);
  return unique;
}

/** Match by path first, then detect moves among the unmatched bundles. */
export function diffBundles(left: Bundle[], right: Bundle[]): Change[] {
  const before = new Map(left.map((b) => [b.path, b]));
  const added: Bundle[] = [];
  const changes: Change[] = [];
  for (const b of right) {
    const old = before.get(b.path);
    if (!old) {
      added.push(b);
      continue;
    }
    const kind = old.fileHash === b.fileHash ? "same" : "chg";
    changes.push({ path: b.path, kind, old, new: b });
    before.delete(b.path);
  }

  // A hash shared by several unmatched paths on either side is ambiguous.
  const oldByHash = uniqueByHash(before.values());
  const newByHash = uniqueByHash(added);
  for (const b of added) {
    const old = oldByHash.get(b.fileHash);
    if (old && newByHash.get(b.fileHash) === b) {
      changes.push({ path: b.path, kind: "mov", old, new: b });
      before.delete(old.path);
    } else {
      changes.push({ path: b.path, kind: "add", new: b });
    }
  }

  for (const old of before.values())
    changes.push({ path: old.path, kind: "rem", old });
  return changes.sort((a, b) =>
    a.path < b.path ? -1 : a.path > b.path ? 1 : 0,
  );
}

/**
 * Versions in which the bundle at `path` got new content, newest first.
 */
export async function loadBundleHistory(path: string): Promise<Bundle[]> {
  const rows: Bundle[] = [];
  let cursor: string | undefined;
  for (let page = 0; page < 5; page++) {
    const { data } = await client.GET("/api/v1/bundle", {
      params: { query: { path, exact: true, limit: 200, cursor } },
    });
    if (!data) break;
    // Older servers can still ignore `exact` during a rolling upgrade.
    rows.push(...data.bundles.filter((b) => b.path === path));
    if (!data.nextCursor) break;
    cursor = data.nextCursor;
  }
  // Rows come newest version first; walk from the oldest and keep each
  // version whose hash differs from the one before it.
  const changed: Bundle[] = [];
  for (let i = rows.length - 1; i >= 0; i--) {
    const b = rows[i]!;
    if (changed.at(-1)?.fileHash !== b.fileHash) changed.push(b);
  }
  return changed.reverse();
}
