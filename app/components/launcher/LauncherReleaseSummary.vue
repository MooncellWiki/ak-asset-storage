<template>
  <div class="release-summary">
    <div class="release-summary__progress">
      <div class="release-summary__status">
        <AkTag :variant="release.readyAt ? 'success' : 'info'" size="sm" dot>
          {{ release.readyAt ? "归档完成" : "归档中" }}
        </AkTag>
        <span class="release-summary__percent">{{ progress }}%</span>
      </div>
      <span
        class="ak-progress ak-progress--sm release-summary__bar"
        :class="{ 'ak-progress--success': release.readyAt }"
        :style="{ '--_v': `${progress}%` }"
        role="progressbar"
        aria-label="已归档文件比例"
        :aria-valuenow="progress"
      />
    </div>

    <KvList>
      <dt>区服</dt>
      <dd>{{ release.region }}</dd>
      <dt>安装包版本</dt>
      <dd class="release-summary__mono">{{ release.packageVersion }}</dd>
      <dt>游戏版本</dt>
      <dd class="release-summary__mono">{{ release.gameVersion }}</dd>
      <dt>已归档文件</dt>
      <dd class="release-summary__num">
        {{ formatCount(release.archivedFiles) }} /
        {{ formatCount(release.totalFiles) }}
      </dd>
      <dt>已归档大小</dt>
      <dd class="release-summary__num">
        {{ formatSize(release.archivedBytes) }} /
        {{ formatSize(release.totalBytes) }}
      </dd>
      <dt>记录时间</dt>
      <dd class="release-summary__num">
        <time :datetime="release.discoveredAt">{{
          formatDateTime(release.discoveredAt)
        }}</time>
      </dd>
      <dt>清单 MD5</dt>
      <dd>
        <code class="release-summary__hash">{{ release.manifestMd5 }}</code>
        <CopyButton
          :text="release.manifestMd5"
          label="复制清单 MD5"
          message="已复制清单 MD5"
        />
      </dd>
    </KvList>

    <div class="release-summary__foot">
      <a
        class="ak-btn ak-btn--sm"
        :href="manifestUrl"
        title="下载服务器保存的原始清单"
      >
        <AsIcon name="download" :size="16" />下载原始清单
      </a>
    </div>
  </div>
</template>

<script setup lang="ts">
import { AkTag } from "@mooncellwiki/prts-design-vue";
import { computed } from "vue";
import { archivedFilePercent } from "~/common/launcher";
import { formatCount, formatDateTime, formatSize } from "~/common/utils";
import AsIcon from "../AsIcon.vue";
import CopyButton from "../CopyButton.vue";
import KvList from "../KvList.vue";
import type { LauncherRelease } from "~/common/launcher";

const props = defineProps<{
  release: LauncherRelease;
  manifestUrl: string;
}>();
const progress = computed(() => archivedFilePercent(props.release));
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.release-summary {
  &__progress {
    padding-bottom: var(--ak-space-4);
    border-bottom: 1px solid var(--ak-border);
  }

  &__status {
    display: flex;
    align-items: center;
    gap: var(--ak-space-2);
    margin-bottom: var(--ak-space-2);
  }

  &__percent {
    @include num;

    margin-left: auto;
    font-weight: 700;
  }

  &__bar {
    display: block;
  }

  &__mono {
    @include mono;
  }

  &__num {
    font-variant-numeric: tabular-nums;
  }

  &__hash {
    @include mono(12px);

    overflow-wrap: anywhere;
    color: var(--ak-fg-muted);
  }

  &__foot {
    display: flex;
    justify-content: flex-end;
    padding-top: var(--ak-space-4);
    border-top: 1px solid var(--ak-border);
  }
}
</style>
