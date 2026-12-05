<template>
  <PageHeader title="页面不存在" en="Not Found" />
  <AkEmpty code="404" title="未找到对应的页面">
    <template #extra>
      <RouterLink class="ak-btn ak-btn--sm" to="/">返回版本列表</RouterLink>
    </template>
  </AkEmpty>
</template>

<script setup lang="ts">
import { AkEmpty } from "@mooncellwiki/prts-design-vue";
import PageHeader from "~/components/PageHeader.vue";
</script>
