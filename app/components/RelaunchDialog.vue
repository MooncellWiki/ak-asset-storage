<template>
  <AkDialog v-model="open" title="重新解包">
    <form id="relaunch-form" @submit.prevent="submit">
      <AkField label="版本">
        <AkInput
          :model-value="`${version.clientVersion}  ${version.resVersion}`"
          readonly
        />
      </AkField>
      <AkField label="基准版本">
        <AkSelect v-model="prevId" :options="prevOptions" />
      </AkField>
      <div class="relaunch__tasks">
        <AkField label="仅执行任务">
          <AkInput v-model="include" placeholder="如 CharSpine,EnemySpine" />
        </AkField>
        <AkField label="排除任务">
          <AkInput v-model="exclude" placeholder="如 Video,Audio" />
        </AkField>
      </div>
      <AkField label="访问令牌" required class="relaunch__last">
        <AkInput v-model="token" type="password" autocomplete="off" />
      </AkField>
      <AkMessage v-if="error" variant="danger" class="relaunch__error">
        {{ error }}
      </AkMessage>
    </form>
    <template #footer>
      <AkButton @click="open = false">取消</AkButton>
      <AkButton
        variant="primary"
        type="submit"
        form="relaunch-form"
        :loading="submitting"
        :disabled="!canSubmit"
      >
        开始解包
      </AkButton>
    </template>
  </AkDialog>
</template>

<script setup lang="ts">
import {
  AkButton,
  AkDialog,
  AkField,
  AkInput,
  AkMessage,
  AkSelect,
  useToast,
} from "@mooncellwiki/prts-design-vue";
import { computed, ref, watch } from "vue";
import { client } from "~/common/client";
import { useVersions, versionOptions } from "~/common/versions";
import type { Version } from "~/common/versions";

const props = defineProps<{ version: Version }>();
const open = defineModel<boolean>({ default: false });

const { versions, previous, byId } = useVersions();
const toast = useToast();

const NO_PREVIOUS_VERSION = "none";
const prevId = ref<number | string | null>(NO_PREVIOUS_VERSION);
const include = ref("");
const exclude = ref("");
const token = ref("");
const submitting = ref(false);
const error = ref("");

const prevOptions = computed(() => {
  const current = versions.value.findIndex((v) => v.id === props.version.id);
  return [
    { label: "不对比（全量解包）", value: NO_PREVIOUS_VERSION },
    ...versionOptions(current < 0 ? [] : versions.value.slice(current + 1)),
  ];
});
const prevVersion = computed(() =>
  typeof prevId.value === "number" ? byId(prevId.value) : undefined,
);

watch(open, (isOpen) => {
  if (!isOpen) return;
  prevId.value = previous(props.version)?.id ?? NO_PREVIOUS_VERSION;
  error.value = "";
});

const canSubmit = computed(
  () =>
    !submitting.value &&
    token.value.length > 0 &&
    (prevId.value === NO_PREVIOUS_VERSION || prevVersion.value != null),
);

async function submit() {
  if (!canSubmit.value) return;
  const prev = prevVersion.value;
  submitting.value = true;
  error.value = "";
  try {
    const { data, response } = await client.POST("/api/v1/docker/launch", {
      body: {
        client_version: props.version.clientVersion,
        res_version: props.version.resVersion,
        prev_client_version: prev?.clientVersion,
        prev_res_version: prev?.resVersion,
        include: include.value.trim() || null,
        exclude: exclude.value.trim() || null,
      },
      headers: { "torappu-auth": token.value },
    });
    if (data) {
      toast.success(`已启动解包任务 ${data.container_name}`);
      open.value = false;
    } else if (response.status === 401) {
      error.value = "访问令牌无效";
    } else if (response.status === 400) {
      error.value = "参数有误，请检查版本号与任务名";
    } else if (response.status === 409) {
      error.value = "已有解包任务正在运行，请等任务结束后再试";
    } else {
      error.value = `启动解包失败（HTTP ${response.status}）`;
    }
  } catch {
    error.value = "无法连接到服务，请稍后重试";
  } finally {
    submitting.value = false;
  }
}
</script>

<style scoped lang="scss">
@use "~/styles/shared" as *;

.relaunch {
  &__tasks {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--ak-space-4);

    @media (max-width: $bp-phone) {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  &__last {
    margin-bottom: 0;
  }

  &__error {
    margin: var(--ak-space-4) 0 0;
  }
}
</style>
