<template>
  <ChangeDetail
    :path="change.path"
    :kind="single ? undefined : change.kind"
    :single="single"
    hash-label="MD5"
    :before="{
      version: formatReleaseLabel(before, duplicates),
      size: change.oldSize,
      hash: change.oldMd5,
    }"
    :after="{
      version: formatReleaseLabel(after, duplicates),
      size: change.newSize,
      hash: change.newMd5,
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

const single = computed(() => props.before.id === props.after.id);
</script>
