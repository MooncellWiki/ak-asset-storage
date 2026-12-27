<template>
  <PaneBox tag="aside" label="详情" head-nowrap>
    <template #head>
      <h2 class="detail__title">
        <ChangeMark v-if="kind" :kind="kind" />
        <span class="detail__path">{{ path }}</span>
      </h2>
    </template>
    <template #head-end>
      <CopyButton :text="path" label="复制路径" size="sm" />
      <button
        type="button"
        class="ak-btn ak-btn--ghost ak-btn--icon ak-btn--sm"
        title="关闭"
        aria-label="关闭"
        @click="emit('close')"
      >
        <AsIcon name="x" :size="16" />
      </button>
    </template>

    <div class="compare" :class="{ 'compare--single': single }">
      <div
        v-for="side in sides"
        :key="side.slot"
        class="compare__col"
        :class="{ 'is-new': side.isNew }"
      >
        <div v-if="side.heading" class="compare__heading">
          {{ side.heading }}
        </div>
        <div class="compare__ver">{{ side.version }}</div>
        <div v-if="side.path" class="compare__path">{{ side.path }}</div>
        <template v-if="side.size != null">
          <div class="compare__size">{{ formatSize(side.size) }}</div>
          <span
            v-if="side.isNew && !single && delta != null && kind !== 'mov'"
            class="compare__delta"
            :class="{ 'is-up': delta > 0, 'is-down': delta < 0 }"
          >
            {{
              kind === "same" || kind === "unk"
                ? "大小未变"
                : formatDelta(delta)
            }}
          </span>
          <div v-if="side.hash" class="compare__hash">
            <code :title="side.hash">{{ side.hash.slice(0, 12) }}…</code>
            <CopyButton
              :text="side.hash"
              :label="`复制 ${hashLabel ?? '校验值'}`"
              :message="`已复制 ${hashLabel ?? '校验值'}`"
            />
          </div>
          <slot :name="side.slot" />
        </template>
        <div v-else class="compare__none">
          {{ side.missing ?? "此版本不存在" }}
        </div>
      </div>
    </div>

    <slot />
    <template v-if="$slots.foot" #foot><slot name="foot" /></template>
  </PaneBox>
</template>

<script setup lang="ts">
import { computed } from "vue";
import { formatDelta, formatSize } from "~/common/utils";
import AsIcon from "../AsIcon.vue";
import ChangeMark from "../ChangeMark.vue";
import CopyButton from "../CopyButton.vue";
import PaneBox from "../layout/PaneBox.vue";
import type { ChangeKind } from "~/common/bundles";

interface Side {
  version: string;
  path?: string;
  size?: number | null;
  hash?: string | null;
  missing?: string;
}

const props = defineProps<{
  path: string;
  kind?: ChangeKind;
  before: Side;
  after: Side;
  /** Hide the left column when inspecting a single version without comparison. */
  single?: boolean;
  hashLabel?: string;
}>();
const emit = defineEmits<{ close: [] }>();
defineSlots<{
  "before-action"?: () => unknown;
  "after-action"?: () => unknown;
  default?: () => unknown;
  foot?: () => unknown;
}>();

const sides = computed(() =>
  props.single
    ? [
        {
          ...props.after,
          heading: "当前版本",
          slot: "after-action" as const,
          isNew: false,
        },
      ]
    : [
        {
          ...props.before,
          heading: "基准版本",
          slot: "before-action" as const,
          isNew: false,
        },
        {
          ...props.after,
          heading: "对比版本",
          slot: "after-action" as const,
          isNew: true,
        },
      ],
);

const delta = computed(() => {
  const { before, after } = props;
  return before.size != null && after.size != null
    ? after.size - before.size
    : undefined;
});
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.detail {
  &__title {
    flex: 1 1 0;
    display: flex;
    align-items: flex-start;
    gap: 8px;
    min-width: 0;
    margin: 0;
    font-size: var(--ak-fs-sm);
    font-weight: 700;
    line-height: 1.45;
  }

  &__path {
    @include mono;

    overflow-wrap: anywhere;
  }
}

// Old / new columns; the new side is subtly tinted.
.compare {
  display: grid;
  grid-template-columns: 1fr 1fr;
  border-bottom: 1px solid var(--ak-border);

  &--single {
    grid-template-columns: 1fr;
  }

  &__col {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
    min-width: 0;
    padding: var(--ak-space-4);

    & + & {
      border-left: 1px solid var(--ak-border);
    }

    &.is-new {
      background: var(--ak-accent-subtle);
    }
  }

  &__heading {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--ak-fg-subtle);
  }

  &__ver {
    font: 600 12px/1.3 var(--ak-font-mono);
    color: var(--ak-fg-muted);
    overflow-wrap: anywhere;
  }

  &__path {
    @include mono(12px);

    overflow-wrap: anywhere;
  }

  &__size {
    margin-top: 2px;
    font: 700 var(--ak-fs-h3) / 1.2 var(--ak-font-label);
    font-variant-numeric: tabular-nums;
  }

  &__delta {
    display: block;
    font-size: var(--ak-fs-sm);
    font-weight: 600;
    color: var(--ak-fg-muted);

    &.is-up {
      color: var(--ak-rt-vup, var(--ak-accent));
    }

    &.is-down {
      color: var(--ak-rt-vdown, var(--ak-warning));
    }
  }

  &__hash {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-bottom: 6px;

    > code {
      @include mono(12px);

      color: var(--ak-fg-muted);
    }
  }

  &__none {
    margin-top: 4px;
    font-size: var(--ak-fs-sm);
    color: var(--ak-fg-subtle);
  }

  @media (max-width: $bp-phone) {
    grid-template-columns: 1fr;

    &__col + &__col {
      border-left: 0;
      border-top: 1px solid var(--ak-border);
    }
  }
}
</style>
