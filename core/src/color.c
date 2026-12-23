/* Colour profiles (ICC), by Little CMS: what a picture's numbers mean, and turning them into those
 * of another profile. `color.rs` has the same functions. Everything handed out was made by malloc. */
#include <lcms2.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static cmsHPROFILE load(const uint8_t *icc, size_t n) {
    if (n == 0)
        return cmsCreate_sRGBProfile();
    cmsHPROFILE p = cmsOpenProfileFromMem(icc, (cmsUInt32Number)n);
    if (p && cmsGetColorSpace(p) != cmsSigRgbData) {
        cmsCloseProfile(p);
        return NULL;
    }
    return p;
}

static void say(cmsHPROFILE p, cmsTagSignature sig, const char *text) {
    cmsMLU *m = cmsMLUalloc(NULL, 1);
    cmsMLUsetASCII(m, "en", "US", text);
    cmsWriteTag(p, sig, m);
    cmsMLUfree(m);
}

/* A profile for red, green and blue from a space's numbers: where its three colours and its white
 * are (x, y), and its curve: ICC's parametric curve number 3, which is Little CMS's 4,
 * y = (ax + b)^g above d, cx below. */
uint8_t *color_make(const double prim[6], const double white[2], const double curve[5], const char *name, size_t *n) {
    cmsCIExyY w = {white[0], white[1], 1};
    cmsCIExyYTRIPLE primaries = {{prim[0], prim[1], 1}, {prim[2], prim[3], 1}, {prim[4], prim[5], 1}};
    cmsToneCurve *c = cmsBuildParametricToneCurve(NULL, 4, curve);
    cmsToneCurve *three[3] = {c, c, c};
    cmsHPROFILE h = c ? cmsCreateRGBProfile(&w, &primaries, three) : NULL;
    if (c)
        cmsFreeToneCurve(c);
    *n = 0;
    if (!h)
        return NULL;
    cmsSetProfileVersion(h, 4.3);
    say(h, cmsSigProfileDescriptionTag, name);
    say(h, cmsSigCopyrightTag, "No copyright, use freely");
    cmsUInt32Number size = 0;
    uint8_t *out = NULL;
    if (cmsSaveProfileToMem(h, NULL, &size) && (out = malloc(size)) && !cmsSaveProfileToMem(h, out, &size)) {
        free(out);
        out = NULL;
    }
    cmsCloseProfile(h);
    if (out)
        *n = size;
    return out;
}

/* Its description, as UTF-8, in `out`. 0 = not a profile of red, green and blue that can be used. */
int color_name(const uint8_t *icc, size_t n, char *out, size_t cap) {
    cmsHPROFILE p = load(icc, n);
    if (!p)
        return 0;
    out[0] = 0;
    cmsGetProfileInfoUTF8(p, cmsInfoDescription, "en", "US", out, (cmsUInt32Number)cap);
    out[cap - 1] = 0;
    cmsCloseProfile(p);
    return 1;
}

/* From one profile to another (no bytes = sRGB), red, green, blue and how much it covers, 8 bits
 * each; the last is handed on as it is. NULL = one of them can't be used. No cache: several threads
 * use the same one at once. */
void *color_transform(const uint8_t *from, size_t nf, const uint8_t *to, size_t nt) {
    cmsHPROFILE a = load(from, nf), b = load(to, nt);
    void *t = NULL;
    if (a && b)
        t = cmsCreateTransform(a, TYPE_RGBA_8, b, TYPE_RGBA_8, INTENT_RELATIVE_COLORIMETRIC, cmsFLAGS_NOCACHE | cmsFLAGS_COPY_ALPHA);
    if (a)
        cmsCloseProfile(a);
    if (b)
        cmsCloseProfile(b);
    return t;
}

void color_run(void *t, const uint8_t *in, uint8_t *out, size_t pixels) {
    cmsDoTransform(t, in, out, (cmsUInt32Number)pixels);
}

void color_free(void *t) {
    cmsDeleteTransform(t);
}

void color_free_bytes(void *p) {
    free(p);
}
