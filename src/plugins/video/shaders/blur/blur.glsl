// Gaussian blur for mpv (vo_gpu), the Picture panel's Blur effect.
// Part of Vestra Player's Picture Adjustments plugin (vestra.video).
// Licence: GPL-3.0-or-later, as the rest of Vestra Player (the repository's LICENSE).
//
// Two separable passes on MAIN (horizontal into VESTRA_BLUR_X, then vertical back into MAIN), each
// 2 * RADIUS + 1 taps with Gaussian weights of SIGMA source pixels. The plugin writes one copy per
// strength level into its data directory with SIGMA and RADIUS set (mpv caches a shader by its
// path, so a level is a file of its own); this file's values are level 3.

//!HOOK MAIN
//!BIND HOOKED
//!SAVE VESTRA_BLUR_X
//!DESC Vestra blur (horizontal)
#define SIGMA 1.5
#define RADIUS 5
vec4 hook() {
    vec4 sum = HOOKED_tex(HOOKED_pos);
    float wsum = 1.0;
    for (int i = 1; i <= RADIUS; i++) {
        float w = exp(-0.5 * float(i * i) / (SIGMA * SIGMA));
        sum += w * (HOOKED_texOff(vec2(float(i), 0.0)) + HOOKED_texOff(vec2(-float(i), 0.0)));
        wsum += 2.0 * w;
    }
    return sum / wsum;
}

//!HOOK MAIN
//!BIND VESTRA_BLUR_X
//!DESC Vestra blur (vertical)
#define SIGMA 1.5
#define RADIUS 5
vec4 hook() {
    vec4 sum = VESTRA_BLUR_X_tex(VESTRA_BLUR_X_pos);
    float wsum = 1.0;
    for (int i = 1; i <= RADIUS; i++) {
        float w = exp(-0.5 * float(i * i) / (SIGMA * SIGMA));
        sum += w * (VESTRA_BLUR_X_texOff(vec2(0.0, float(i))) + VESTRA_BLUR_X_texOff(vec2(0.0, -float(i))));
        wsum += 2.0 * w;
    }
    return sum / wsum;
}
