<template>
  <ChangeDetail
    :path="change.path"
    :kind="single ? undefined : change.kind"
    :single="single"
    :hash-label="hashLabel"
    :before="{
      version: formatReleaseLabel(before, duplicates),
      size: change.oldSize,
      hash: change.oldMd5 ?? change.oldCrc64,
    }"
    :after="{
      version: formatReleaseLabel(after, duplicates),
      size: change.newSize,
      hash: change.newMd5 ?? change.newCrc64,
    }"
    @close="emit('close')"
  >
    <template v-if="!single" #before-action>
      <LauncherFileDownload :release-id="before.id" :path="change.path" />
    </template>
    <template #after-action>
      <LauncherFileDownload
        :release-id="after.id"
        :path="change.path"
        primary
      />
    </template>
    <p v-if="change.kind === 'unk'" class="launcher-detail-note">
      两个版本的校验算法不同，两侧文件都归档完成后才能确认内容是否相同。
    </p>
  </ChangeDetail>
</template>

<script setup lang="ts">
import { computed } from "vue";
import { formatReleaseLabel } from "~/common/launcher";
import ChangeDetail from "../diff/ChangeDetail.vue";
import LauncherFileDownload from "./LauncherFileDownload.vue";
import type { LauncherChange } from "./LauncherChangeTable.vue";
import type { components } from "~/common/schema";

type Release = components["schemas"]["LauncherRelease"];
const props = defineProps<{
  change: LauncherChange;
  before: Release;
  after: Release;
  duplicates?: Set<string>;
}>();
const emit = defineEmits<{ close: [] }>();

const hashLabel = computed(() => {
  const { oldMd5, newMd5, oldCrc64, newCrc64 } = props.change;
  if (!oldMd5 && !newMd5) return "CRC64";
  return oldCrc64 || newCrc64 ? "校验值" : "MD5";
});
const single = computed(() => props.before.id === props.after.id);
</script>

<style scoped lang="scss">
.launcher-detail-note {
  margin: 0;
  padding: var(--ak-space-4);
  font-size: var(--ak-fs-sm);
  color: var(--ak-fg-muted);
}
</style>
