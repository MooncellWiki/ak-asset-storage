<template>
  <section class="preview" :aria-label="entry.name">
    <div class="preview__head">
      <PathBar :segments="segments" :copy="entry.path" copy-label="复制路径" />
    </div>
    <div class="preview__bar">
      <div class="preview__meta">
        <span>{{ formatSize(entry.size) }}</span>
        <span class="preview__sep" aria-hidden="true">·</span>
        <span>更新于 {{ formatDateTime(entry.modified_at) }}</span>
      </div>
      <div
        v-if="tabs"
        class="ak-tabs preview__tabs"
        role="tablist"
        aria-label="查看方式"
      >
        <button
          v-for="(label, i) in tabs"
          :key="label"
          type="button"
          class="ak-tab"
          :class="{ 'is-active': pretty === (i === 0) }"
          role="tab"
          :aria-selected="pretty === (i === 0)"
          @click="pretty = i === 0"
        >
          {{ label }}
        </button>
      </div>
      <div class="preview__actions">
        <a
          v-if="wikiPage"
          class="ak-btn ak-btn--sm"
          :href="wikiPage"
          target="_blank"
          rel="noopener"
        >
          <AsIcon name="external" :size="16" />在 PRTS 查看
        </a>
        <button
          type="button"
          class="ak-btn ak-btn--ghost ak-btn--sm"
          @click="copy(absoluteUrl(url), '已复制直链')"
        >
          <AsIcon name="link" :size="16" />复制直链
        </button>
        <button
          v-if="text !== undefined"
          type="button"
          class="ak-btn ak-btn--sm"
          @click="copy(shown, '已复制文件内容')"
        >
          <AsIcon name="copy" :size="16" />复制内容
        </button>
        <a
          v-if="!downloadOnly"
          class="ak-btn ak-btn--primary ak-btn--sm"
          :href="url"
          :download="entry.name"
        >
          <AsIcon name="download" :size="16" />下载
        </a>
      </div>
    </div>

    <div v-if="kind === 'image'" class="preview__media is-checker">
      <img :src="url" :alt="entry.name" />
    </div>
    <div v-else-if="kind === 'audio'" class="preview__media">
      <audio controls preload="metadata" :src="url"></audio>
    </div>
    <div v-else-if="kind === 'video'" class="preview__media">
      <video controls preload="metadata" :src="url"></video>
    </div>
    <AkEmpty
      v-else-if="tooLarge"
      icon="empty"
      :title="`文件体积较大（${formatSize(entry.size)}），请下载后查看`"
    >
      <template #extra>
        <a
          class="ak-btn ak-btn--sm ak-btn--primary"
          :href="url"
          :download="entry.name"
        >
          <AsIcon name="download" :size="16" />下载文件
        </a>
      </template>
    </AkEmpty>
    <template v-else-if="isText">
      <AkEmpty v-if="failed" icon="warn" title="文件内容加载失败" />
      <PaneNote v-else-if="text === undefined"
        ><AkSkeleton text :repeat="12"
      /></PaneNote>
      <MarkdownView v-else-if="isMarkdown && pretty" :text="text" />
      <CodeView
        v-else
        :text="shown"
        :lang="kind === 'json' ? 'json' : lang"
        :wrap="(kind === 'text' && !lang) || (kind === 'json' && !pretty)"
      />
    </template>
    <AkEmpty v-else icon="empty" title="暂不支持在线预览此类型文件">
      <template #extra>
        <a
          class="ak-btn ak-btn--sm ak-btn--primary"
          :href="url"
          :download="entry.name"
        >
          <AsIcon name="download" :size="16" />下载文件
        </a>
      </template>
    </AkEmpty>
  </section>
</template>

<script setup lang="ts">
import { AkEmpty, AkSkeleton } from "@mooncellwiki/prts-design-vue";
import { computed, ref, watch } from "vue";
import { useCopy } from "~/common/clipboard";
import { languageOf } from "~/common/highlight";
import {
  absoluteUrl,
  assetUrl,
  fileKind,
  formatDateTime,
  formatSize,
} from "~/common/utils";
import { loadStoryPages, storyScript } from "~/common/wiki";
import AsIcon from "../AsIcon.vue";
import CodeView from "../CodeView.vue";
import PaneNote from "../layout/PaneNote.vue";
import MarkdownView from "../MarkdownView.vue";
import PathBar from "../PathBar.vue";
import type { PathSegment } from "../PathBar.vue";
import type { AssetEntry } from "./entries";

/**
 * Full-width file preview stage: path breadcrumb, compact metadata + actions
 * bar, and type-aware media / highlighted text / Markdown preview.
 */
const props = defineProps<{
  entry: AssetEntry;
  segments: PathSegment[];
}>();

/** Text files larger than this are offered as a download only. */
const MAX_PREVIEW = 1024 * 1024;

const copy = useCopy();
const url = computed(() => assetUrl(props.entry.path));
const kind = computed(() => fileKind(props.entry.name));
const lang = computed(() => languageOf(props.entry.name));
const isMarkdown = computed(() =>
  /\.(?:md|markdown)$/iu.test(props.entry.name),
);
const isText = computed(
  () => kind.value === "json" || kind.value === "text" || !!lang.value,
);
const tooLarge = computed(() => isText.value && props.entry.size > MAX_PREVIEW);
const downloadOnly = computed(
  () =>
    tooLarge.value ||
    (kind.value !== "image" &&
      kind.value !== "audio" &&
      kind.value !== "video" &&
      !isText.value),
);

const text = ref<string>();
const failed = ref(false);
/** Formatted JSON / rendered Markdown, or the raw source */
const pretty = ref(true);
let request = 0;
watch(
  () => props.entry.path,
  async () => {
    const seq = ++request;
    text.value = undefined;
    failed.value = false;
    pretty.value = true;
    if (!isText.value || tooLarge.value) return;
    try {
      const response = await fetch(url.value);
      if (!response.ok) throw new Error(String(response.status));
      const body = await response.text();
      if (seq === request) text.value = body;
    } catch {
      if (seq === request) failed.value = true;
    }
  },
  { immediate: true },
);

/** Pretty-printed JSON, or undefined when the text is not valid JSON. */
const formatted = computed(() => {
  if (kind.value !== "json" || text.value === undefined) return undefined;
  try {
    return JSON.stringify(JSON.parse(text.value), undefined, 2);
  } catch {
    return undefined;
  }
});
const tabs = computed(() => {
  if (formatted.value !== undefined) return ["格式化", "原始"];
  if (isMarkdown.value && text.value !== undefined) return ["预览", "源码"];
  return undefined;
});
const shown = computed(
  () => (pretty.value && formatted.value) || text.value || "",
);

/** The wiki page of a story script, when there is one. */
const wikiPage = ref<string>();
watch(
  () => props.entry.path,
  async (path) => {
    wikiPage.value = undefined;
    const script = storyScript(path);
    if (!script) return;
    const pages = await loadStoryPages([script]);
    if (path === props.entry.path) wikiPage.value = pages.get(script);
  },
  { immediate: true },
);
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.preview {
  min-width: 0;
  background: var(--ak-bg-surface);
  border: 1px solid var(--ak-border);

  :deep(.ak-empty) {
    margin: var(--ak-space-4);
  }

  &__head {
    padding: var(--ak-space-3) var(--ak-space-4);
    border-bottom: 1px solid var(--ak-border);
  }

  &__bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--ak-space-2) var(--ak-space-4);
    min-height: 44px;
    padding: var(--ak-space-2) var(--ak-space-4);
    border-bottom: 1px solid var(--ak-border);
  }

  &__meta {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: var(--ak-fs-sm);
    font-variant-numeric: tabular-nums;
    color: var(--ak-fg-muted);
  }

  &__sep {
    color: var(--ak-fg-subtle);
  }

  &__tabs {
    border-bottom: 0;
  }

  &__actions {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-left: auto;
  }

  &__media {
    display: grid;
    place-items: center;
    min-height: 240px;
    padding: var(--ak-space-4);

    &.is-checker {
      @include checker;
    }

    > img,
    > video {
      display: block;
      max-width: 100%;
      max-height: 74vh;
      object-fit: contain;
    }

    > audio {
      width: min(100%, 560px);
    }
  }
}
</style>
