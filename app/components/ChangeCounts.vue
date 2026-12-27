<template>
  <span v-if="total > 0" class="change-counts" :title="summary">
    {{ formatCount(total) }}
  </span>
</template>

<script setup lang="ts">
import { computed } from "vue";
import { KIND_LABEL } from "~/common/bundles";
import { formatCount } from "~/common/utils";
import type { ChangeKind } from "~/common/bundles";

/**
 * Compact total count for a tree directory, with the per-kind breakdown in the
 * tooltip so directory names stay legible instead of being crowded by 4 badges.
 */
const props = defineProps<{ counts: Record<ChangeKind, number> }>();

const ORDER: ChangeKind[] = ["add", "chg", "mov", "rem", "unk", "same"];
const total = computed(() =>
  ORDER.reduce((sum, kind) => sum + props.counts[kind], 0),
);
const summary = computed(() =>
  ORDER.flatMap((kind) =>
    props.counts[kind]
      ? [`${KIND_LABEL[kind]} ${formatCount(props.counts[kind])}`]
      : [],
  ).join(" · "),
);
</script>

<style scoped lang="scss">
.change-counts {
  font-variant-numeric: tabular-nums;
  font-size: 11px;
  font-weight: 500;
  color: var(--ak-fg-muted);
}
</style>
