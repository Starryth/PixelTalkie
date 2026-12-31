/* 给音频线程用的最小接口：放好模型 → 建立状态 → 每次处理 10 毫秒 */
#include <stdlib.h>
#include "rnnoise.h"
#include "rnnoise_data.h"

#define EXPORT(name) __attribute__((export_name(#name)))
#define FRAME 480

#define GRU(n) \
  linear_init(&m->gru##n##_input, a, "gru" #n "_input_bias", "gru" #n "_input_subias", "gru" #n "_input_weights_int8", "gru" #n "_input_weights_float", "gru" #n "_input_weights_idx", NULL, "gru" #n "_input_scale", 384, 1152) || \
  linear_init(&m->gru##n##_recurrent, a, "gru" #n "_recurrent_bias", "gru" #n "_recurrent_subias", "gru" #n "_recurrent_weights_int8", "gru" #n "_recurrent_weights_float", "gru" #n "_recurrent_weights_idx", "gru" #n "_recurrent_weights_diag", "gru" #n "_recurrent_scale", 384, 1152)

int init_rnnoise(RNNoise *m, const WeightArray *a)
{
  return linear_init(&m->conv1, a, "conv1_bias", NULL, NULL, "conv1_weights_float", NULL, NULL, NULL, 195, 128) ||
         linear_init(&m->conv2, a, "conv2_bias", "conv2_subias", "conv2_weights_int8", "conv2_weights_float", NULL, NULL, "conv2_scale", 384, 384) ||
         GRU(1) || GRU(2) || GRU(3) ||
         linear_init(&m->dense_out, a, "dense_out_bias", NULL, NULL, "dense_out_weights_float", NULL, NULL, NULL, 1536, 32) ||
         linear_init(&m->vad_dense, a, "vad_dense_bias", NULL, NULL, "vad_dense_weights_float", NULL, NULL, NULL, 1536, 1);
}

static float frame[FRAME];

EXPORT(alloc) void *alloc(int bytes) { return aligned_alloc(64, (bytes + 63) / 64 * 64); }
EXPORT(create) DenoiseState *create(const void *model, int bytes) { return rnnoise_create(rnnoise_model_from_buffer(model, bytes)); }
EXPORT(buffer) float *buffer(void) { return frame; }
/* 原地处理 buffer() 里的 480 个采样（范围 -1..1），返回这一段是人声的把握 */
EXPORT(process) float process(DenoiseState *st)
{
  int i;
  float out[FRAME], voice;
  for (i = 0; i < FRAME; i++) frame[i] *= 32768.f;
  voice = rnnoise_process_frame(st, out, frame);
  for (i = 0; i < FRAME; i++) frame[i] = out[i] * (1.f / 32768.f);
  return voice;
}
