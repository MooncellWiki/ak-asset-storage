<template>
  <PageHeader title="PC 客户端" en="PC Client">
    <PageTool icon="history" @click="openProgress">归档进度</PageTool>
    <PageTool v-if="pair" icon="link" @click="copyLink">复制链接</PageTool>
  </PageHeader>

  <AkEmpty
    v-if="!releases.length && releasesError"
    :icon="false"
    title="无法加载版本列表"
  >
    <template #icon
      ><AsIcon name="warn" :size="48" class="ak-empty__icon"
    /></template>
    <template #extra>
      <button type="button" class="ak-btn ak-btn--sm" @click="loadReleases()">
        <AsIcon name="refresh" :size="16" />重试
      </button>
    </template>
  </AkEmpty>
  <AkEmpty
    v-else-if="!releases.length && !loadingReleases"
    :icon="false"
    title="暂无 PC 客户端记录"
  >
    <template #icon
      ><AsIcon name="empty" :size="48" class="ak-empty__icon"
    /></template>
  </AkEmpty>
  <PaneBox v-else-if="!releases.length" aria-busy="true">
    <PaneNote><AkSkeleton text :repeat="5" /></PaneNote>
  </PaneBox>

  <template v-else>
    <AsToolbar class="launcher-toolbar">
      <div class="launcher-versions">
        <VersionSelect
          v-model="compareModel"
          :options="options"
          class="launcher-select"
          label="基准版本"
          placeholder="基准版本"
        />
        <button
          type="button"
          class="ak-btn ak-btn--icon ak-btn--sm launcher-swap"
          title="交换基准与对比版本"
          aria-label="交换版本"
          :disabled="sameRelease"
          @click="swap"
        >
          <AsIcon name="swap" :size="16" />
        </button>
        <VersionSelect
          v-model="selectedModel"
          :options="options"
          class="launcher-select"
          label="对比版本"
          placeholder="对比版本"
        />
        <button
          v-if="nextBefore != null"
          type="button"
          class="ak-btn ak-btn--ghost ak-btn--sm launcher-older"
          :disabled="loadingReleases"
          @click="loadReleases(true)"
        >
          <AsIcon name="history" :size="16" />
          {{ loadingReleases ? "加载中…" : "加载更早" }}
        </button>
      </div>
      <div class="launcher-filters">
        <KindToggles
          v-if="!sameRelease"
          v-model="kinds"
          :counts="diffReady ? counts : undefined"
        />
        <AkSearch
          v-model="keyword"
          class="launcher-search"
          size="sm"
          placeholder="筛选路径"
          label="筛选路径"
        />
      </div>
    </AsToolbar>

    <AkMessage v-if="releasesError" class="launcher-message" variant="danger">
      {{ releasesError }}
    </AkMessage>

    <SplitView side-label="目录" narrow>
      <template #side>
        <PaneNote v-if="loadingDiff"><AkSkeleton text :repeat="8" /></PaneNote>
        <FileTree
          v-else-if="diffReady"
          :label="sameRelease ? '安装文件目录' : '有变更的目录'"
          :roots="tree.roots"
          :children-of="tree.childrenOf"
          :expanded="expanded"
          :selected="detail ? changeFileId(detail.path) : directory"
          :expand-all="q.trim() !== ''"
          :highlight="q"
          :empty-note="() => '没有符合条件的文件'"
          @select="selectTreeNode"
          @toggle="toggle"
        />
      </template>
      <template v-if="release" #side-foot>
        <button type="button" class="launcher-status" @click="infoOpen = true">
          <span class="launcher-status__row">
            <span
              class="launcher-status__dot"
              :class="{ 'is-ready': release.readyAt }"
              aria-hidden="true"
            ></span>
            <span class="launcher-status__label">
              {{ release.readyAt ? "归档完成" : "归档中" }}
            </span>
            <span class="launcher-status__meta">
              {{ releaseProgress }}% · {{ formatSize(release.totalBytes) }}
            </span>
            <span class="launcher-status__more">详情</span>
          </span>
          <span
            v-if="!release.readyAt"
            class="ak-progress ak-progress--sm launcher-status__bar"
            :style="{ '--_v': `${releaseProgress}%` }"
            role="progressbar"
            aria-label="已归档文件比例"
            :aria-valuenow="releaseProgress"
          />
        </button>
      </template>

      <PaneBox
        class="launcher-results"
        :label="resultLabel"
        :aria-busy="loadingDiff"
      >
        <template #head>
          <nav class="launcher-crumbs" aria-label="所在位置">
            <template v-for="(seg, i) in dirSegments" :key="seg.path">
              <i v-if="i > 0">/</i>
              <b v-if="i === dirSegments.length - 1" aria-current="page">{{
                seg.label
              }}</b>
              <button
                v-else
                type="button"
                class="launcher-crumbs__link"
                @click="directory = seg.path"
              >
                {{ seg.label }}
              </button>
            </template>
          </nav>
          <span v-if="diffReady" class="launcher-count">
            {{ formatCount(rows.length) }} 项
          </span>
        </template>
        <template v-if="diffReady" #head-end>
          <AkSwitch v-model="withSubdirs" size="sm">含子目录</AkSwitch>
        </template>
        <PaneNote v-if="loadingDiff"><AkSkeleton text :repeat="6" /></PaneNote>
        <AkEmpty v-else-if="diffError" :icon="false" :title="diffError">
          <template #icon
            ><AsIcon name="warn" :size="48" class="ak-empty__icon"
          /></template>
          <template #extra>
            <button type="button" class="ak-btn ak-btn--sm" @click="loadDiff">
              <AsIcon name="refresh" :size="16" />重试
            </button>
          </template>
        </AkEmpty>
        <AkEmpty
          v-else-if="!rows.length"
          :icon="false"
          :title="
            noChanges ? '这两个版本之间没有文件变更' : '没有符合条件的文件'
          "
        >
          <template #icon>
            <AsIcon
              :name="noChanges ? 'check' : 'search'"
              :size="48"
              class="ak-empty__icon"
            />
          </template>
          <template #extra>
            <button
              v-if="noChanges"
              type="button"
              class="ak-btn ak-btn--sm"
              @click="kinds.same = true"
            >
              显示未变更文件
            </button>
            <button
              v-else
              type="button"
              class="ak-btn ak-btn--sm"
              @click="resetView"
            >
              清除筛选
            </button>
          </template>
        </AkEmpty>
        <LauncherChangeTable
          v-else
          :changes="pageRows"
          :selected="detail?.path"
          :single="sameRelease"
          @select="selectedFile = $event"
        />
        <template v-if="rows.length > PAGE_SIZE" #foot>
          <span class="launcher-count">{{ range }}</span>
          <AkPagination
            v-model="page"
            class="launcher-pager"
            :item-count="rows.length"
            :page-size="PAGE_SIZE"
          />
        </template>
      </PaneBox>
      <template v-if="wide && detail && baseRelease && release" #detail>
        <LauncherFileDetail
          :change="detail"
          :before="baseRelease"
          :after="release"
          :duplicates="duplicates"
          @close="closeDetail"
        />
      </template>
    </SplitView>

    <AkDialog
      v-if="!wide && baseRelease && release"
      class="launcher-detail-dialog"
      label="文件详情"
      size="sm"
      :closable="false"
      :model-value="detail != null"
      @update:model-value="closeDetail"
    >
      <LauncherFileDetail
        v-if="detail"
        :change="detail"
        :before="baseRelease"
        :after="release"
        :duplicates="duplicates"
        @close="closeDetail"
      />
    </AkDialog>

    <AkDialog v-model="infoOpen" title="版本归档信息" size="md">
      <LauncherReleaseSummary
        v-if="release"
        :release="release"
        :manifest-url="manifestUrl"
      />
    </AkDialog>
  </template>

  <AkDialog v-model="progressOpen" title="各版本归档进度" size="md">
    <LauncherArchiveProgress v-if="progressLoaded" />
  </AkDialog>
</template>

<script setup lang="ts">
import {
  AkDialog,
  AkEmpty,
  AkMessage,
  AkPagination,
  AkSearch,
  AkSkeleton,
  AkSwitch,
} from "@mooncellwiki/prts-design-vue";
import { useMediaQuery } from "@vueuse/core";
import { computed, onMounted, ref, shallowRef, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { client } from "~/common/client";
import { useCopy } from "~/common/clipboard";
import {
  archivedFilePercent,
  duplicatePackageVersions,
  fetchLauncherReleases,
  formatReleaseLabel,
} from "~/common/launcher";
import { formatCount, formatSize, parentPath } from "~/common/utils";
import AsIcon from "~/components/AsIcon.vue";
import {
  buildChangeTree,
  changeFileId,
  useChangeFilters,
} from "~/components/diff/changes";
import KindToggles from "~/components/diff/KindToggles.vue";
import LauncherArchiveProgress from "~/components/launcher/LauncherArchiveProgress.vue";
import LauncherChangeTable from "~/components/launcher/LauncherChangeTable.vue";
import LauncherFileDetail from "~/components/launcher/LauncherFileDetail.vue";
import LauncherReleaseSummary from "~/components/launcher/LauncherReleaseSummary.vue";
import AsToolbar from "~/components/layout/AsToolbar.vue";
import PaneBox from "~/components/layout/PaneBox.vue";
import PaneNote from "~/components/layout/PaneNote.vue";
import SplitView from "~/components/layout/SplitView.vue";
import VersionSelect from "~/components/layout/VersionSelect.vue";
import PageHeader from "~/components/PageHeader.vue";
import PageTool from "~/components/PageTool.vue";
import FileTree from "~/components/tree/FileTree.vue";
import type { LauncherRelease } from "~/common/launcher";
import type { LauncherChange } from "~/components/launcher/LauncherChangeTable.vue";
import type { TreeNode } from "~/components/tree/model";

const PAGE_SIZE = 100;
const CHANGE_KINDS = new Map<string, LauncherChange["kind"]>([
  ["added", "add"],
  ["modified", "chg"],
  ["deleted", "rem"],
  ["unknown", "unk"],
  ["unchanged", "same"],
]);
const route = useRoute();
const router = useRouter();
const copy = useCopy();
const releases = ref<LauncherRelease[]>([]);
const progressOpen = ref(false);
const progressLoaded = ref(false);
const infoOpen = ref(false);
const nextBefore = ref<number | null>();
const loadingReleases = ref(true);
const releasesError = ref("");

function openProgress() {
  progressLoaded.value = true;
  progressOpen.value = true;
}

interface ReleasePair {
  from: number;
  to: number;
}

const defaultPair = computed(() => {
  const [latest, ...older] = releases.value;
  const previous = older.find((r) => r.region === latest?.region);
  return latest ? { from: (previous ?? latest).id, to: latest.id } : undefined;
});
const queryPair = computed<ReleasePair | undefined>(() => {
  const diff = route.query.diff;
  const match =
    typeof diff === "string" ? /^([1-9]\d*)\.\.\.([1-9]\d*)$/.exec(diff) : null;
  const from = Number(match?.[1]);
  const to = Number(match?.[2]);
  return Number.isSafeInteger(from) && Number.isSafeInteger(to)
    ? { from, to }
    : undefined;
});
const pair = computed(() =>
  defaultPair.value ? (queryPair.value ?? defaultPair.value) : undefined,
);
const sameRelease = computed(
  () => pair.value != null && pair.value.from === pair.value.to,
);
const resultLabel = computed(() =>
  sameRelease.value ? "文件清单" : "版本差异",
);

function setPair({ from, to }: ReleasePair) {
  void router.replace({ query: { ...route.query, diff: `${from}...${to}` } });
}

/** VersionSelect models use null for the placeholder; release ids stay numeric. */
function releaseModel(side: keyof ReleasePair) {
  return computed({
    get: () => pair.value?.[side] ?? null,
    set: (value) => {
      if (pair.value && value != null)
        setPair({ ...pair.value, [side]: Number(value) });
    },
  });
}
const selectedModel = releaseModel("to");
const compareModel = releaseModel("from");
const release = computed(() =>
  releases.value.find((r) => r.id === pair.value?.to),
);
const baseRelease = computed(() =>
  releases.value.find((r) => r.id === pair.value?.from),
);
const releaseProgress = computed(() =>
  release.value ? archivedFilePercent(release.value) : 0,
);
const duplicates = computed(() => duplicatePackageVersions(releases.value));
const options = computed(() =>
  releases.value.map((r) => ({
    value: r.id,
    label: formatReleaseLabel(r, duplicates.value),
  })),
);
const manifestUrl = computed(() => {
  const base = (import.meta.env.VITE_API_PATH ?? "").replace(/\/$/, "");
  return `${base}/api/v1/launcher/releases/${pair.value?.to}/manifest`;
});

const changes = shallowRef<LauncherChange[]>([]);
const diffReady = ref(false);
const loadingDiff = ref(false);
const diffError = ref("");
let diffRequest = 0;

const {
  kinds,
  keyword,
  q,
  matched,
  counts,
  visible: filteredChanges,
  resetFilters,
} = useChangeFilters(changes);
const visible = computed(() =>
  sameRelease.value ? matched.value : filteredChanges.value,
);
const tree = computed(() => buildChangeTree(visible.value, !sameRelease.value));
const expanded = ref(new Set([""]));
const directory = ref("");
const selectedFile = ref<string>();
const detail = computed(() =>
  selectedFile.value == null
    ? undefined
    : visible.value.find((change) => change.path === selectedFile.value),
);
const wide = useMediaQuery("(width > 1399px)");
const withSubdirs = ref(true);

watch(tree, ({ childrenOf }) => {
  if (!childrenOf(directory.value)) {
    directory.value = "";
    expanded.value.add("");
  }
});
watch(detail, (change) => {
  if (!change) closeDetail();
});

function closeDetail() {
  selectedFile.value = undefined;
}

function selectTreeNode(node: TreeNode) {
  if (node.isDir) {
    directory.value = node.path;
    closeDetail();
  } else {
    selectedFile.value = node.path;
  }
}

function toggle(path: string, open: boolean) {
  if (open) expanded.value.add(path);
  else expanded.value.delete(path);
}

function resetView() {
  resetFilters();
  directory.value = "";
  closeDetail();
  withSubdirs.value = true;
  expanded.value.add("");
}

const dirSegments = computed(() => {
  const segments = [{ label: "全部", path: "" }];
  const parts = directory.value ? directory.value.split("/") : [];
  parts.forEach((label, i) => {
    segments.push({ label, path: parts.slice(0, i + 1).join("/") });
  });
  return segments;
});

const noChanges = computed(
  () =>
    !sameRelease.value &&
    !kinds.value.same &&
    changes.value.every((change) => change.kind === "same"),
);
const rows = computed(() => {
  const dir = directory.value;
  const order = { add: 0, chg: 1, mov: 2, rem: 3, unk: 4, same: 5 };
  const list = !withSubdirs.value
    ? visible.value.filter((change) => parentPath(change.path) === dir)
    : dir
      ? visible.value.filter((change) => change.path.startsWith(`${dir}/`))
      : visible.value;
  return sameRelease.value
    ? list
    : [...list].sort((a, b) => order[a.kind] - order[b.kind]);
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

function swap() {
  if (pair.value) setPair({ from: pair.value.to, to: pair.value.from });
}

function copyLink() {
  void copy(location.href, "已复制链接");
}

/** Mirrors the API's order: newest package version first, then newest id. */
function versionKey(version: string) {
  return (version.match(/\d{1,18}/g) ?? []).map(BigInt);
}
function compareReleases(a: LauncherRelease, b: LauncherRelease) {
  const x = versionKey(a.packageVersion);
  const y = versionKey(b.packageVersion);
  for (let i = 0; i < Math.min(x.length, y.length); i++)
    if (x[i] !== y[i]) return x[i]! > y[i]! ? -1 : 1;
  return y.length - x.length || b.id - a.id;
}

function mergeReleases(items: LauncherRelease[]) {
  const combined = new Map(releases.value.map((r) => [r.id, r]));
  for (const item of items) combined.set(item.id, item);
  releases.value = [...combined.values()].sort(compareReleases);
}

async function loadReleases(more = false) {
  loadingReleases.value = true;
  releasesError.value = "";
  try {
    const data = await fetchLauncherReleases({
      limit: PAGE_SIZE,
      before: more ? (nextBefore.value ?? undefined) : undefined,
    });
    mergeReleases(data.releases);
    nextBefore.value = data.nextBefore;
  } catch (err) {
    releasesError.value =
      err instanceof Error ? err.message : "无法加载版本列表";
  } finally {
    loadingReleases.value = false;
  }
}

async function loadDiff() {
  const comparison = pair.value;
  const request = ++diffRequest;
  changes.value = [];
  directory.value = "";
  closeDetail();
  expanded.value = new Set([""]);
  diffReady.value = false;
  diffError.value = "";
  loadingDiff.value = comparison != null;
  if (!comparison) return;
  const { from, to } = comparison;
  try {
    const missing = [...new Set([from, to])].filter(
      (id) => !releases.value.some((item) => item.id === id),
    );
    if (missing.length) {
      const linked = await Promise.all(
        missing.map(async (id) => {
          const { data, response } = await client.GET(
            "/api/v1/launcher/releases/{id}",
            { params: { path: { id } } },
          );
          if (!data)
            throw new Error(`无法加载版本 #${id}（HTTP ${response.status}）`);
          return data;
        }),
      );
      if (request !== diffRequest) return;
      mergeReleases(linked);
    }
    const { data, response } = await client.GET("/api/v1/launcher/diff/files", {
      params: { query: { from, to } },
    });
    if (request !== diffRequest) return;
    if (!data) throw new Error(`无法加载版本差异（HTTP ${response.status}）`);
    changes.value = data.map((change) => {
      const kind = CHANGE_KINDS.get(change.change);
      if (!kind) throw new Error("无法加载版本差异（未知的变更类型）");
      return { ...change, kind };
    });
    diffReady.value = true;
  } catch (err) {
    if (request === diffRequest)
      diffError.value = err instanceof Error ? err.message : "无法加载版本差异";
  } finally {
    if (request === diffRequest) loadingDiff.value = false;
  }
}

watch([defaultPair, queryPair], ([defaults, query]) => {
  if (defaults && !query) setPair(defaults);
});
watch([() => pair.value?.from, () => pair.value?.to], loadDiff);
onMounted(() => void loadReleases());
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.launcher-message {
  margin-bottom: var(--ak-space-4);
}

.launcher-versions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--ak-space-2);
  max-width: 100%;
}

.launcher-select {
  min-width: 12rem;
}

.launcher-filters {
  flex: 1 1 36rem;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--ak-space-2) var(--ak-space-3);
  min-width: 0;
}

.launcher-search {
  width: min(100%, 240px);
  margin-left: auto;

  @media (max-width: $bp-phone) {
    width: 100%;
    margin-left: 0;
  }
}

.launcher-crumbs {
  @include mono(15px);

  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px 6px;
  min-width: 0;
  line-height: 1.4;

  > i {
    font-style: normal;
    color: var(--ak-fg-subtle);
  }

  > b {
    font-weight: 700;
    color: var(--ak-fg);
    overflow-wrap: anywhere;
  }

  &__link {
    all: unset;
    color: var(--ak-link);
    cursor: pointer;

    &:hover {
      text-decoration: underline;
    }

    &:focus-visible {
      outline: 2px solid var(--ak-focus);
      outline-offset: 2px;
    }
  }
}

.launcher-status {
  all: unset;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 6px;
  width: 100%;
  padding: 2px 0;
  font-size: var(--ak-fs-xs);
  color: var(--ak-fg-secondary);
  cursor: pointer;

  &:hover &__more {
    color: var(--ak-link);
    text-decoration: underline;
  }

  &:focus-visible {
    outline: 2px solid var(--ak-focus);
    outline-offset: 2px;
  }

  &__row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  &__dot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--ak-info);

    &.is-ready {
      background: var(--ak-success);
    }
  }

  &__label {
    font-weight: 600;
    white-space: nowrap;
  }

  &__meta {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
    color: var(--ak-fg-muted);
  }

  &__more {
    flex: none;
    margin-left: auto;
    color: var(--ak-fg-muted);
    white-space: nowrap;
  }

  &__bar {
    display: block;
  }
}

.launcher-count {
  color: var(--ak-fg-muted);
  font-variant-numeric: tabular-nums;
}

.launcher-pager {
  margin-left: auto;
}

.launcher-detail-dialog {
  :deep(.ak-dialog__body) {
    padding: 0;
  }

  :deep(.pane) {
    border: 0;
  }
}

@media (max-width: $bp-phone) {
  .launcher-versions {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    width: 100%;
  }

  .launcher-select {
    grid-column: 1;
    width: 100%;
  }

  .launcher-swap {
    grid-area: 1 / 2 / 3 / 3;
  }

  .launcher-older {
    justify-self: start;
  }
}
</style>
