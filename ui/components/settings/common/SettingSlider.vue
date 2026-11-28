<script setup>
import { computed } from "vue";

const props = defineProps({
  modelValue: { type: Number, required: true },
  min: { type: Number, default: 0 },
  max: { type: Number, default: 100 },
  step: { type: Number, default: 1 },
  disabled: { type: Boolean, default: false },
  ariaLabel: { type: String, default: undefined },
  formatter: { type: Function, default: (value) => String(value) },
});

const emit = defineEmits(["update:modelValue", "change"]);

const percent = computed(() => {
  const span = props.max - props.min;
  if (span <= 0) return 0;
  return Math.min(100, Math.max(0, ((props.modelValue - props.min) / span) * 100));
});

function onInput(event) {
  emit("update:modelValue", Number(event.target.value));
}

function onChange(event) {
  emit("change", Number(event.target.value));
}
</script>

<template>
  <div class="setting-slider" :class="{ disabled }">
    <input
      type="range"
      class="slider-input"
      :value="modelValue"
      :min="min"
      :max="max"
      :step="step"
      :disabled="disabled"
      :aria-label="ariaLabel"
      :style="{ '--slider-percent': `${percent}%` }"
      @input="onInput"
      @change="onChange"
    />
    <span class="slider-value">{{ formatter(modelValue) }}</span>
  </div>
</template>

<style scoped>
.setting-slider {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 230px;
}

.setting-slider.disabled {
  opacity: 0.5;
}

.slider-input {
  -webkit-appearance: none;
  appearance: none;
  flex: 1;
  height: 6px;
  border-radius: 3px;
  background: linear-gradient(
    to right,
    var(--primary-color) 0%,
    var(--primary-color) var(--slider-percent),
    var(--control-border) var(--slider-percent),
    var(--control-border) 100%
  );
  outline: none;
  cursor: pointer;
}

.slider-input:disabled {
  cursor: default;
}

.slider-input::-webkit-slider-thumb {
  -webkit-appearance: none;
  appearance: none;
  width: 16px;
  height: 16px;
  border-radius: 50%;
  background: #ffffff;
  border: 2px solid var(--primary-color);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.2);
  cursor: pointer;
  transition: transform 0.15s ease;
}

.slider-input:not(:disabled)::-webkit-slider-thumb:hover {
  transform: scale(1.15);
}

.slider-value {
  min-width: 44px;
  text-align: right;
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  color: var(--text-secondary);
}
</style>
