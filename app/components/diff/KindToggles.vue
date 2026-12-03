<template>
  <div
    class="kinds"
    :class="{ 'kinds--moves': showMoves }"
    role="group"
    aria-label="变更类型"
  >
    <button
      v-for="k in kinds"
      :key="k"
      type="button"
      class="kinds__kind"
      :class="`is-${k}`"
      :aria-pressed="model[k]"
      @click="model = { ...model, [k]: !model[k] }"
    >
      {{ KIND_LABEL[k] }}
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
 * Change-kind toggles. Each cell is its own colour:
 * pressed = tinted with the colour, released = grey with the count struck out.
 */
const props = defineProps<{
  counts?: Record<ChangeKind, number>;
  showMoves?: boolean;
}>();
const model = defineModel<Record<ChangeKind, boolean>>({ required: true });

const KINDS: ChangeKind[] = ["add", "chg", "mov", "rem", "same"];
const kinds = computed(() =>
  KINDS.filter((kind) => kind !== "mov" || props.showMoves),
);
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.kinds {
  display: inline-flex;
  border: 1px solid var(--ak-border-strong);

  &__kind {
    @include kind-colors;

    all: unset;
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 28px;
    padding: 0 12px;
    font-size: var(--ak-fs-xs);
    white-space: nowrap;
    color: var(--ak-fg-muted);
    cursor: pointer;
    transition:
      background var(--ak-dur-fast),
      color var(--ak-dur-fast);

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
      background: var(--_bg);
      color: var(--_c);
      box-shadow: inset 0 -2px var(--_c);
    }

    > b {
      font-weight: 700;
      font-variant-numeric: tabular-nums;
    }

    &[aria-pressed="false"] > b {
      text-decoration: line-through;
    }

    @media (max-width: $bp-phone) {
      padding-inline: var(--ak-space-2);
    }
  }

  @media (max-width: 479px) {
    &--moves {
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
    &:not(.kinds--moves) {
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
