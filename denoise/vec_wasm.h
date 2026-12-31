/* RNNoise 网络运算的 WebAssembly 向量版本，代替 vec.h 里逐个计算的写法 */
#ifndef VEC_WASM_H
#define VEC_WASM_H
#include <math.h>
#include <wasm_simd128.h>

/* 输入按 7 位量化，先存成 16 位，省去每次展开 */
static inline void quantize(short *q, const float *x, int n)
{
   int i;
   for (i=0;i<n;i++) q[i] = (short)floorf(.5f+127*x[i]);
}

/* 一块权重是 8 个输出 × 4 个输入。每个输出先得到两个半和，最后再合并 */
static inline void block8x4(v128_t acc[4], const opus_int8 *w, const short *q)
{
   v128_t x = wasm_v128_load64_splat(q);
   acc[0] = wasm_i32x4_add(acc[0], wasm_i32x4_dot_i16x8(wasm_i16x8_load8x8(w), x));
   acc[1] = wasm_i32x4_add(acc[1], wasm_i32x4_dot_i16x8(wasm_i16x8_load8x8(w+8), x));
   acc[2] = wasm_i32x4_add(acc[2], wasm_i32x4_dot_i16x8(wasm_i16x8_load8x8(w+16), x));
   acc[3] = wasm_i32x4_add(acc[3], wasm_i32x4_dot_i16x8(wasm_i16x8_load8x8(w+24), x));
}

static inline v128_t join(v128_t a, v128_t b)
{
   return wasm_f32x4_convert_i32x4(wasm_i32x4_add(wasm_i32x4_shuffle(a, b, 0, 2, 4, 6), wasm_i32x4_shuffle(a, b, 1, 3, 5, 7)));
}

static inline void finish8(float *out, const v128_t acc[4], const float *scale)
{
   wasm_v128_store(out, wasm_f32x4_mul(join(acc[0], acc[1]), wasm_v128_load(scale)));
   wasm_v128_store(out+4, wasm_f32x4_mul(join(acc[2], acc[3]), wasm_v128_load(scale+4)));
}

static inline void sparse_cgemv8x4(float *out, const opus_int8 *w, const int *idx, const float *scale, int rows, int cols, const float *x)
{
   int i, j;
   short q[2048];
   quantize(q, x, cols);
   for (i=0;i<rows;i+=8)
   {
      v128_t acc[4] = {wasm_i32x4_const_splat(0), wasm_i32x4_const_splat(0), wasm_i32x4_const_splat(0), wasm_i32x4_const_splat(0)};
      int blocks = *idx++;
      for (j=0;j<blocks;j++, w+=32) block8x4(acc, w, q + *idx++);
      finish8(out+i, acc, scale+i);
   }
}

static inline void cgemv8x4(float *out, const opus_int8 *w, const float *scale, int rows, int cols, const float *x)
{
   int i, j;
   short q[2048];
   quantize(q, x, cols);
   for (i=0;i<rows;i+=8)
   {
      v128_t acc[4] = {wasm_i32x4_const_splat(0), wasm_i32x4_const_splat(0), wasm_i32x4_const_splat(0), wasm_i32x4_const_splat(0)};
      for (j=0;j<cols;j+=4, w+=32) block8x4(acc, w, q + j);
      finish8(out+i, acc, scale+i);
   }
}
#endif
