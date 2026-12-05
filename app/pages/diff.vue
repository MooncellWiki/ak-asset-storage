<template>
  <PageHeader title="变更" en="Diff">
    <PageTool
      v-if="pair.right"
      icon="copy"
      @click="
        copy(torappuCommand(pair.right, pair.left), '已复制 torappu 命令')
      "
    >
      复制 torappu 命令
    </PageTool>
    <PageTool icon="link" @click="copyLink">复制链接</PageTool>
  </PageHeader>

  <AsToolbar class="diff-toolbar">
    <div class="diff-versions">
      <VersionSelect
        v-model="leftId"
        :options="options"
        placeholder="基准版本"
        label="基准版本"
      />
      <button
        type="button"
        class="ak-btn ak-btn--icon ak-btn--sm"
        title="交换基准与对比版本"
        aria-label="交换两边"
        @click="swap"
      >
        <AsIcon name="swap" :size="16" />
      </button>
      <VersionSelect
        v-model="rightId"
        :options="options"
        placeholder="对比版本"
        label="对比版本"
      />
    </div>
    <div class="diff-filters">
      <KindToggles
        v-model="kinds"
        :counts="loadState === 'ready' ? counts : undefined"
        show-moves
      />
      <AkSearch
        v-model="keyword"
        class="diff-search"
        size="sm"
        placeholder="筛选路径"
        label="筛选路径"
      />
    </div>
  </AsToolbar>

  <AkMessage
    v-if="unfinished.length > 0"
    class="diff-unfinished"
    variant="warning"
    show-icon
  >
    {{ unfinished.join("、") }}
    仍在下载中，当前仅展示已入库的部分，完整变更请待下载完成后查看。
  </AkMessage>

  <AkEmpty v-if="state === 'error'" code="503" title="无法加载版本列表">
    <template #extra>
      <button type="button" class="ak-btn ak-btn--sm" @click="reload">
        <AsIcon name="refresh" :size="16" />重试
      </button>
    </template>
  </AkEmpty>
  <AkEmpty
    v-else-if="state === 'ready' && !pair.valid"
    icon="info"
    title="请选择两个版本进行对比"
  />
  <AkEmpty
    v-else-if="sameVersion"
    icon="info"
    title="所选两个版本相同，请切换其中一个"
  />
  <AkEmpty
    v-else-if="loadState === 'error'"
    icon="warn"
    title="无法加载资源包列表"
  >
    <template #extra>
      <button type="button" class="ak-btn ak-btn--sm" @click="loadLists">
        <AsIcon name="refresh" :size="16" />重试
      </button>
    </template>
  </AkEmpty>
  <AkEmpty
    v-else-if="loadState === 'ready' && noChanges && !kinds.same"
    icon="check"
    title="这两个版本之间没有资源包变更"
  />

  <SplitView v-else side-label="目录" narrow>
    <template #side>
      <PaneNote v-if="loadState !== 'ready'"
        ><AkSkeleton text :repeat="8"
      /></PaneNote>
      <FileTree
        v-else
        label="有变更的目录"
        :roots="tree.roots"
        :children-of="tree.childrenOf"
        :expanded="expanded"
        :selected="treeSelected"
        :expand-all="q.trim() !== ''"
        :highlight="q"
        @select="onTreeSelect"
        @toggle="toggle"
      />
    </template>

    <PaneBox label="变更列表">
      <template #head>
        <PathBar :segments="dirSegments" />
        <span class="diff-dim">{{ formatCount(rows.length) }} 项</span>
      </template>
      <template #head-end>
        <AkSwitch v-model="withSubdirs" size="sm">含子目录</AkSwitch>
      </template>
      <PaneNote v-if="loadState !== 'ready'"
        ><AkSkeleton text :repeat="10"
      /></PaneNote>
      <AkEmpty
        v-else-if="rows.length === 0"
        icon="search"
        title="没有符合条件的变更"
      >
        <template #extra>
          <button type="button" class="ak-btn ak-btn--sm" @click="resetFilters">
            清除筛选
          </button>
        </template>
      </AkEmpty>
      <ChangeTable
        v-else
        :rows="pageRows"
        :selected="selectedBundle"
        @select="selectTableChange"
      />
      <template v-if="rows.length > PAGE_SIZE" #foot>
        <span class="diff-dim">{{ range }}</span>
        <AkPagination
          v-model="page"
          class="diff-pager"
          :item-count="rows.length"
          :page-size="PAGE_SIZE"
        />
      </template>
    </PaneBox>

    <template
      v-if="selectedBundle && loadState === 'ready' && pair.right"
      #detail
    >
      <BundleDetail
        :path="selectedBundle"
        :left="pair.left"
        :right="pair.right"
        :before="selectedChange?.old"
        :after="selectedChange?.new"
        :kind="selectedChange?.kind"
        @close="setQuery({ bundle: undefined })"
      />
    </template>
  </SplitView>
</template>

<script setup lang="ts">
import {
  AkEmpty,
  AkMessage,
  AkPagination,
  AkSearch,
  AkSkeleton,
  AkSwitch,
} from "@mooncellwiki/prts-design-vue";
import { computed, ref, shallowRef, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { diffBundles, loadVersionBundles } from "~/common/bundles";
import { useCopy } from "~/common/clipboard";
import { formatCount, parentPath } from "~/common/utils";
import { torappuCommand, useVersions, versionOptions } from "~/common/versions";
import AsIcon from "~/components/AsIcon.vue";
import BundleDetail from "~/components/diff/BundleDetail.vue";
import {
  buildChangeTree,
  changeFileId,
  changeTreePaths,
  useChangeFilters,
} from "~/components/diff/changes";
import ChangeTable from "~/components/diff/ChangeTable.vue";
import KindToggles from "~/components/diff/KindToggles.vue";
import AsToolbar from "~/components/layout/AsToolbar.vue";
import PaneBox from "~/components/layout/PaneBox.vue";
import PaneNote from "~/components/layout/PaneNote.vue";
import SplitView from "~/components/layout/SplitView.vue";
import VersionSelect from "~/components/layout/VersionSelect.vue";
import PageHeader from "~/components/PageHeader.vue";
import PageTool from "~/components/PageTool.vue";
import PathBar from "~/components/PathBar.vue";
import FileTree from "~/components/tree/FileTree.vue";
import type { Bundle, Change } from "~/common/bundles";
import type { PathSegment } from "~/components/PathBar.vue";
import type { TreeNode } from "~/components/tree/model";

const PAGE_SIZE = 100;

const route = useRoute();
const router = useRouter();
const copy = useCopy();
const { versions, state, latest, byRes, byId, previous, reload } =
  useVersions();

type QueryPatch = Record<string, string | undefined>;
function queryWith(patch: QueryPatch) {
  const query: Record<string, string> = {};
  for (const [k, v] of Object.entries({ ...route.query, ...patch }))
    if (typeof v === "string" && v !== "") query[k] = v;
  return { query };
}
function setQuery(patch: QueryPatch) {
  void router.replace(queryWith(patch));
}

// ── versions: ?diff=<left res>...<right res>, the latest two by default ──
// An empty left side compares against nothing (everything in `right` is
// added); the oldest version's bundle history links there.
const pair = computed(() => {
  const [l = "", r = ""] = String(route.query.diff ?? "").split("...");
  const left = byRes(l);
  const right = byRes(r);
  return { left, right, valid: Boolean(right && (left || l === "")) };
});
watch(
  [state, () => route.query.diff],
  () => {
    if (state.value !== "ready" || route.query.diff || !latest.value) return;
    setQuery({
      diff: `${previous(latest.value)?.resVersion ?? ""}...${latest.value.resVersion}`,
    });
  },
  { immediate: true },
);
const options = computed(() => versionOptions(versions.value));
function pick(side: "left" | "right", id: string | number | null | undefined) {
  const v = byId(Number(id));
  const { left, right } = pair.value;
  const l = side === "left" ? v : left;
  const r = side === "right" ? v : right;
  setQuery({ diff: `${l?.resVersion ?? ""}...${r?.resVersion ?? ""}` });
}
const leftId = computed({
  get: () => pair.value.left?.id ?? null,
  set: (id) => pick("left", id),
});
const rightId = computed({
  get: () => pair.value.right?.id ?? null,
  set: (id) => pick("right", id),
});
function swap() {
  const { left, right } = pair.value;
  setQuery({ diff: `${right?.resVersion ?? ""}...${left?.resVersion ?? ""}` });
}

/** Versions still downloading list only some of their bundles. */
const unfinished = computed(() =>
  [pair.value.left, pair.value.right].flatMap((v) =>
    v && !v.isReady ? [v.resVersion] : [],
  ),
);

// ── bundle lists of both versions ──
const before = shallowRef<Bundle[]>();
const after = shallowRef<Bundle[]>();
const loadState = ref<"idle" | "loading" | "ready" | "error">("idle");
let request = 0;
async function loadLists() {
  const { left, right, valid } = pair.value;
  const seq = ++request;
  if (!valid || !right) {
    loadState.value = "idle";
    return;
  }
  loadState.value = "loading";
  try {
    const [a, b] = await Promise.all([
      left ? loadVersionBundles(left.id) : [],
      loadVersionBundles(right.id),
    ]);
    if (seq !== request) return;
    before.value = a;
    after.value = b;
    loadState.value = "ready";
  } catch {
    if (seq === request) loadState.value = "error";
  }
}
watch(
  () => [pair.value.left?.id, pair.value.right?.id, pair.value.valid],
  loadLists,
  { immediate: true },
);

const changes = computed<Change[]>(() =>
  loadState.value === "ready" && before.value && after.value
    ? diffBundles(before.value, after.value)
    : [],
);
const noChanges = computed(() => changes.value.every((c) => c.kind === "same"));

const { kinds, keyword, q, counts, visible, resetFilters } =
  useChangeFilters(changes);
const tree = computed(() => buildChangeTree(visible.value));

// ── tree: ?dir=<directory>&bundle=<path> ──
const dir = computed(() =>
  typeof route.query.dir === "string" ? route.query.dir : "",
);
const bundle = computed(() =>
  typeof route.query.bundle === "string" ? route.query.bundle : undefined,
);

const selectedChange = computed(() => {
  const path = bundle.value;
  if (!path) return undefined;
  return (
    changes.value.find((c) => c.path === path) ??
    changes.value.find((c) => c.kind === "mov" && c.old.path === path)
  );
});
const selectedBundle = computed(
  () => selectedChange.value?.path ?? bundle.value,
);
const treeBundle = computed(() => {
  const change = selectedChange.value;
  if (change && bundle.value && changeTreePaths(change).includes(bundle.value))
    return bundle.value;
  return selectedBundle.value;
});

const expanded = ref(new Set<string>([""]));
function toggle(path: string, open = !expanded.value.has(path)) {
  const next = new Set(expanded.value);
  if (open) next.add(path);
  else next.delete(path);
  expanded.value = next;
}
watch(
  dir,
  (d) => {
    const next = new Set(expanded.value);
    for (let p = d; p; p = parentPath(p)) next.add(p);
    expanded.value = next;
  },
  { immediate: true },
);
/** The tree highlights whatever was picked last: a directory or a bundle. */
const treeSelected = ref(
  treeBundle.value ? changeFileId(treeBundle.value) : dir.value,
);
watch(dir, (d) => {
  treeSelected.value = d;
});
watch(treeBundle, (b) => {
  if (b) treeSelected.value = changeFileId(b);
});
function onTreeSelect(node: TreeNode) {
  if (node.isDir) setQuery({ dir: node.path || undefined });
  else setQuery({ bundle: node.path });
}

// ── table: changes in the selected directory, added first ──
const withSubdirs = ref(true);
function inDir(path: string) {
  const d = dir.value;
  return withSubdirs.value
    ? d === "" || path.startsWith(`${d}/`)
    : parentPath(path) === d;
}
function selectTableChange(change: Change) {
  setQuery({ bundle: changeTreePaths(change).find(inDir) });
}
const rows = computed(() => {
  const order = { add: 0, chg: 1, mov: 2, rem: 3, same: 4 };
  return visible.value
    .filter((c) => changeTreePaths(c).some(inDir))
    .sort((a, b) => order[a.kind] - order[b.kind]);
});
const page = ref(1);
watch(rows, () => {
  page.value = 1;
});
const pageRows = computed(() =>
  rows.value.slice((page.value - 1) * PAGE_SIZE, page.value * PAGE_SIZE),
);
const range = computed(
  () =>
    `${formatCount((page.value - 1) * PAGE_SIZE + 1)}–${formatCount(
      Math.min(page.value * PAGE_SIZE, rows.value.length),
    )} / ${formatCount(rows.value.length)}`,
);

const dirSegments = computed<PathSegment[]>(() => {
  const segments: PathSegment[] = [
    { label: "全部", to: queryWith({ dir: undefined }) },
  ];
  const parts = dir.value ? dir.value.split("/") : [];
  parts.forEach((name, i) => {
    segments.push({
      label: name,
      to: queryWith({ dir: parts.slice(0, i + 1).join("/") }),
    });
  });
  return segments;
});

const sameVersion = computed(
  () => pair.value.left && pair.value.left.id === pair.value.right?.id,
);
function copyLink() {
  void copy(location.href, "已复制链接");
}
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.diff-unfinished {
  margin-bottom: var(--ak-space-4);
}

.diff-versions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--ak-space-2);
  max-width: 100%;
}

.diff-filters {
  flex: 1 1 44rem;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--ak-space-2) var(--ak-space-3);
  min-width: 0;
}

.diff-search {
  width: min(100%, 240px);
  margin-left: auto;

  @media (max-width: $bp-phone) {
    width: 100%;
    margin-left: 0;
  }
}

.diff-dim {
  color: var(--ak-fg-muted);
}

.diff-pager {
  margin-left: auto;
}
</style>
