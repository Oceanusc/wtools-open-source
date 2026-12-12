<!-- Ported from ZTools (MIT), a4d0459. See licenses/ZTools-MIT.txt. -->
<template>
  <img
    ref="imgRef"
    :src="displaySrc"
    :class="['adaptive-icon', adaptiveClass]"
    v-bind="$attrs"
    @error="onError"
  />
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useColorScheme } from '../shared/appearance-adapter.js'
import { analyzeImage as analyzeSource } from '../shared/appearance-adapter.js'

const props = defineProps<{
  src?: string | null
  alt?: string
  forceAdaptive?: boolean // 强制启用自适应（跳过检测）
}>()

const emit = defineEmits<{
  (e: 'error', event: Event): void
}>()

const { isDark } = useColorScheme()
const analysisResult = ref<{
  isSimpleIcon: boolean
  mainColor: string | null
  isDark: boolean
  needsAdaptation: boolean
} | null>(null)

const isVisible = ref(false)
const imgRef = ref<HTMLImageElement>()
const TRANSPARENT_PIXEL =
  "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='1' height='1'%3E%3C/svg%3E"

const displaySrc = computed(() => (isVisible.value && props.src ? props.src : TRANSPARENT_PIXEL))

// 分析图片
async function analyzeImage(): Promise<void> {
  const src = props.src
  if (!src) return
  try {
    const result = await analyzeSource(src)
    if (src === props.src) analysisResult.value = result
  } catch (error) {
    console.error('[AdaptiveIcon] 图片分析失败:', error)
    if (src === props.src) analysisResult.value = null
  }
}

// 计算自适应类名
const adaptiveClass = computed(() => {
  if (props.forceAdaptive) {
    return 'force-adaptive'
  }

  if (!analysisResult.value?.needsAdaptation) {
    return ''
  }

  // 自适应反色规则：图标颜色和背景颜色相同时反色
  // - 深色图标 + 深色模式 → 反色（黑色变白色）
  // - 浅色图标 + 浅色模式 → 反色（白色变黑色）
  const shouldInvert = analysisResult.value.isDark === isDark.value

  if (shouldInvert) {
    return 'adaptive-invert'
  }

  return ''
})

// 错误处理
function onError(event: Event): void {
  emit('error', event)
}

function reveal() {
  isVisible.value = true
  if (props.src) analyzeImage()
}

// 监听 src 变化，重新分析（仅在已可见时）
watch(
  () => props.src,
  () => {
    analysisResult.value = null
    if (isVisible.value && props.src) {
      analyzeImage()
    }
  }
)

onMounted(() => {
  if (!imgRef.value) return
  callbacks.set(imgRef.value, reveal)
  observer.observe(imgRef.value)
})

onBeforeUnmount(() => {
  if (imgRef.value) stopObserving(imgRef.value)
})
</script>

<script lang="ts">
const callbacks = new WeakMap<Element, () => void>()
const observer = new IntersectionObserver(entries => {
  for (const entry of entries) {
    if (!entry.isIntersecting) continue
    const reveal = callbacks.get(entry.target)
    stopObserving(entry.target)
    reveal?.()
  }
}, { rootMargin: '200px' })

function stopObserving(element: Element) {
  observer.unobserve(element)
  callbacks.delete(element)
}

export default {
  name: 'AdaptiveIcon',
  inheritAttrs: false
}
</script>

<style scoped>
.adaptive-icon {
  background: transparent;
  display: block;
}

/* 深色模式下反色 */
.adaptive-icon.adaptive-invert {
  filter: invert(1) brightness(1.1);
}

/* 强制自适应模式 - 仅在深色模式下应用 */
@media (prefers-color-scheme: dark) {
  .adaptive-icon.force-adaptive {
    filter: invert(1) brightness(1.1);
  }
}
</style>
