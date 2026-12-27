<template>
  <div class="launcher-changes">
    <table
      class="ak-table ak-table--compact"
      :aria-label="single ? '文件清单' : '版本差异表'"
    >
      <thead>
        <tr>
          <th v-if="!single" class="launcher-changes__mark">
            <span class="ak-sr-only">变更</span>
          </th>
          <th>路径</th>
          <th class="launcher-changes__num">大小</th>
          <th v-if="!single" class="launcher-changes__num">变化</th>
        </tr>
      </thead>
      <tbody>
        <tr
          v-for="row in rows"
          :key="row.path"
          class="launcher-changes__row"
          :class="[
            !single && `is-${row.kind}`,
            { 'is-selected': row.path === selected },
          ]"
          :aria-selected="row.path === selected"
          @click="emit('select', row.path)"
        >
          <td v-if="!single" class="launcher-changes__mark">
            <ChangeMark :kind="row.kind" aria-hidden="true" />
          </td>
          <td class="launcher-changes__path">
            <button
              type="button"
              class="launcher-changes__file"
              :aria-expanded="row.path === selected"
              @click.stop="emit('select', row.path)"
            >
              <LauncherPath :path="row.path" />
            </button>
          </td>
          <td class="launcher-changes__num">
            {{ row.size != null ? formatSize(row.size) : "—" }}
          </td>
          <template v-if="!single">
            <td
              v-if="row.delta != null"
              class="launcher-changes__num launcher-changes__delta"
              :class="{ 'is-up': row.delta > 0, 'is-down': row.delta < 0 }"
            >
              <span class="ak-sr-only">{{ row.label }}</span>
              {{ formatDelta(row.delta) }}
            </td>
            <td v-else class="launcher-changes__num launcher-changes__dim">
              {{ row.label }}
            </td>
          </template>
        </tr>
      </tbody>
    </table>
  </div>
</template>

<script setup lang="ts">
import { computed } from "vue";
import { KIND_LABEL } from "~/common/bundles";
import { formatDelta, formatSize } from "~/common/utils";
import ChangeMark from "../ChangeMark.vue";
import LauncherPath from "./LauncherPath.vue";
import type { ChangeKind } from "~/common/bundles";
import type { components } from "~/common/schema";

export type LauncherChange = components["schemas"]["LauncherDiff"] & {
  kind: ChangeKind;
};

/**
 * Compact, scannable PC client file table matching the Android diff table.
 * Full old/new sizes, checksums, and download actions live in LauncherFileDetail.
 */
const props = defineProps<{
  changes: LauncherChange[];
  selected?: string;
  single?: boolean;
}>();
const emit = defineEmits<{ select: [path: string] }>();

const rows = computed(() =>
  props.changes.map((change) => {
    const { path, kind, oldSize, newSize } = change;
    return {
      path,
      kind,
      label: KIND_LABEL[kind],
      size: newSize ?? oldSize,
      delta:
        kind === "chg" && oldSize != null && newSize != null
          ? newSize - oldSize
          : undefined,
    };
  }),
);
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.launcher-changes {
  overflow-x: auto;

  &__row {
    @include kind-colors;

    cursor: pointer;

    &.is-add > td:first-child,
    &.is-chg > td:first-child,
    &.is-rem > td:first-child,
    &.is-unk > td:first-child,
    &.is-same > td:first-child {
      box-shadow: inset 3px 0 var(--_c);
    }

    &.is-rem > td,
    &.is-same > td {
      color: var(--ak-fg-muted);
    }
  }

  &__mark {
    width: 28px;
  }

  &__path {
    width: 100%;
    max-width: 0;
  }

  &__file {
    display: block;
    width: 100%;
    padding: 0;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: inherit;
    cursor: pointer;

    &:focus-visible {
      outline: 2px solid var(--ak-focus);
      outline-offset: 2px;
    }
  }

  &__num {
    @include num;
  }

  &__dim {
    color: var(--ak-fg-muted);
  }

  &__delta {
    color: var(--ak-fg-muted);

    &.is-up {
      color: var(--ak-rt-vup, var(--ak-accent));
    }

    &.is-down {
      color: var(--ak-rt-vdown, var(--ak-warning));
    }
  }
}
</style>
