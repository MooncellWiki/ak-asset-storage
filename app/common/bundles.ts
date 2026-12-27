import { client } from "./client";
import type { components } from "./schema";

export type Bundle = components["schemas"]["BundleDetails"];
/**
 * `same`: on both sides with the same content, listed only on request.
 * `unk`: PC files whose content cannot be compared until both are archived.
 */
export type ChangeKind = "add" | "chg" | "mov" | "rem" | "unk" | "same";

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
  unk: "?",
  same: "=",
};
export const KIND_LABEL: Record<ChangeKind, string> = {
  add: "新增",
  chg: "修改",
  mov: "移动",
  rem: "删除",
  unk: "待确认",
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

/** First appearance and content changes at this exact path, newest first. */
export async function loadBundleHistory(path: string): Promise<Bundle[]> {
  const { data } = await client.GET("/api/v1/bundle/history", {
    params: { query: { path } },
  });
  if (!data) throw new Error("bundle history unavailable");
  return data;
}
