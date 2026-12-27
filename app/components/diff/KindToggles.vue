<template>
  <div
    class="kinds"
    :class="{ 'kinds--five': kinds.length > 4 }"
    role="group"
    aria-label="变更类型"
  >
    <button
      v-for="k in kinds"
      :key="k"
      type="button"
      class="kinds__kind"
      :class="[`is-${k}`, { 'is-zero': counts && counts[k] === 0 }]"
      :aria-pressed="model[k]"
      @click="model = { ...model, [k]: !model[k] }"
    >
      <span class="kinds__dot" aria-hidden="true"></span>
      <span>{{ KIND_LABEL[k] }}</span>
      <b>{{ counts ? formatCount(counts[k]) : "–" }}</b>
    </button>
  </div>
</template>

<script setup lang="ts">
import { computed } from "vue";
import { KIND_LABEL } from "~/common/bundles";
import { formatCount } from "~/common/utils";
import type { ChangeKind } from "~/common/bundles";

/**
 * Change-kind toggles: calm neutral chrome with a semantic dot & underline
 * when active, dimmed cleanly when inactive or zero.
 */
const props = defineProps<{
  counts?: Record<ChangeKind, number>;
  showMoves?: boolean;
}>();
const model = defineModel<Record<ChangeKind, boolean>>({ required: true });

const KINDS: ChangeKind[] = ["add", "chg", "mov", "rem", "unk", "same"];
const kinds = computed(() =>
  KINDS.filter((kind) => {
    if (kind === "mov") return props.showMoves;
    // Rare: only while comparing PC regions that are still being archived.
    if (kind === "unk") return !!props.counts?.unk;
    return true;
  }),
);
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.kinds {
  display: inline-flex;
  border: 1px solid var(--ak-border);

  &__kind {
    @include kind-colors;

    all: unset;
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 10px;
    font-size: var(--ak-fs-xs);
    white-space: nowrap;
    color: var(--ak-fg-muted);
    background: var(--ak-bg-surface);
    cursor: pointer;
    transition:
      background var(--ak-dur-fast),
      color var(--ak-dur-fast),
      opacity var(--ak-dur-fast);

    & + & {
      border-left: 1px solid var(--ak-border);
    }

    &:hover {
      background: var(--ak-bg-hover);
      color: var(--ak-fg);
    }

    &:focus-visible {
      outline: 2px solid var(--ak-focus);
      outline-offset: -2px;
    }

    &[aria-pressed="true"] {
      background: color-mix(in srgb, var(--_c) 7%, var(--ak-bg-surface));
      color: var(--ak-fg);
      box-shadow: inset 0 -2px var(--_c);

      .kinds__dot {
        background: var(--_c);
      }

      > b {
        color: var(--_c);
      }
    }

    &[aria-pressed="false"] {
      opacity: 0.58;
    }

    &.is-zero {
      opacity: 0.45;
    }

    > b {
      font-weight: 700;
      font-variant-numeric: tabular-nums;
      color: var(--ak-fg-muted);
    }

    @media (max-width: $bp-phone) {
      padding-inline: var(--ak-space-2);
    }
  }

  &__dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--ak-border-strong);
  }

  @media (max-width: 479px) {
    &--five {
      display: grid;
      grid-template-columns: repeat(3, 1fr);
      flex-basis: 100%;

      .kinds__kind:nth-child(4) {
        border-left: 0;
      }

      .kinds__kind:nth-child(n + 4) {
        border-top: 1px solid var(--ak-border);
      }

      .kinds__kind:last-child {
        grid-column: span 2;
      }
    }
  }

  @media (max-width: 359px) {
    &:not(.kinds--five) {
      display: grid;
      grid-template-columns: repeat(2, 1fr);
      flex-basis: 100%;

      .kinds__kind:nth-child(3) {
        border-left: 0;
      }

      .kinds__kind:nth-child(n + 3) {
        border-top: 1px solid var(--ak-border);
      }
    }
  }
}
</style>
