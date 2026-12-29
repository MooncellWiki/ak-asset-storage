import { computed, shallowReactive, watch } from "vue";
import { gamedataVersions, regionDir, REGIONS } from "./assetPath";
import { client } from "./client";
import type { Region } from "./assetPath";
import type { Ref } from "vue";

const dirs = shallowReactive(new Map<Region, string[]>());
const pending = new Set<Region>();

async function loadDirs(region: Region) {
  if (dirs.has(region) || pending.has(region)) return;
  pending.add(region);
  try {
    const { data } = await client.GET("/api/v1/files/{path}", {
      params: { path: { path: regionDir(region) } },
    });
    if (data)
      dirs.set(
        region,
        data.children.filter((c) => c.is_dir).map((c) => c.name),
      );
  } catch {
    // Direct links still work. Retry the listing on the next visit.
  } finally {
    pending.delete(region);
  }
}

export function useGamedataDirs(region?: Ref<Region>) {
  void loadDirs("CN");
  if (region) watch(region, loadDirs, { immediate: true });

  const regions = computed(() =>
    REGIONS.filter(
      (r) =>
        r.value === "CN" ||
        r.value === region?.value ||
        dirs.get("CN")?.includes(r.value),
    ),
  );
  const versions = computed(() =>
    gamedataVersions(dirs.get(region?.value ?? "CN") ?? []),
  );
  return { regions, versions };
}
