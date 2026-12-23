/* WebP, AVIF, HEIC, JPEG XL, JPEG XR, TIFF (reading) and JPEG (writing), by the libraries of the system.
 *
 * In Rust every one of these would need its structures written out by hand; here the compiler takes
 * them from the libraries' own headers. What goes in and out is two structures (`native.rs` has the
 * same two), and everything handed out was made by malloc.
 *
 * A picture is rows of red, green, blue and how much it covers, 8 bits each. */
#define _GNU_SOURCE
#include <math.h>
#include <setjmp.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <jpeglib.h>
#include <jxl/cms.h>
#include <jxl/decode.h>
#include <jxl/encode.h>
#include <jxl/thread_parallel_runner.h>
#include <JXRGlue.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>
#include <libheif/heif.h>
#include <libheif/heif_sequences.h>
#include <tiffio.h>
#include <webp/decode.h>
#include <webp/demux.h>
#include <webp/encode.h>
#include <webp/mux.h>

typedef struct {
    uint8_t *at;
    size_t n;
} Part;

/* A picture that was read. */
typedef struct {
    uint32_t w, h;
    uint8_t *px;
    Part icc, exif, xmp;
    /* How many pictures there are in the file; this is the first. */
    uint32_t pages;
    /* How many pixels there is memory for: set before the call. */
    uint64_t most;
    /* Its colours by number (ITU-T H.273) where it has no profile: 0 = not said. */
    uint8_t primaries, transfer;
    /* 1: px is red, green, blue and alpha in 16 bits each, as this machine keeps them; 2: in floating-point
     * numbers (float), light as scRGB has it (Rec. 709's colours, 1 = 80 nits, brighter kept). */
    uint8_t deep;
    /* The brightest it says it gets, in nits; 0 = not said. */
    double peak;
    /* What went wrong. */
    char why[200];
} Got;

/* A picture to write, and how. */
typedef struct {
    uint32_t w, h;
    const uint8_t *px;
    Part icc, exif, xmp;
    double dpi;
    /* Something shows through somewhere. */
    int32_t clear;
    int32_t quality, lossless, lossless_alpha, effort, preset;
    /* 420, 422 or 444: how finely the colors are kept. */
    int32_t chroma;
    /* Not 0: nobody is waiting for it any more. */
    const volatile uint8_t *stop;
} Give;

static int no(char *why, const char *how, ...) {
    va_list a;
    va_start(a, how);
    vsnprintf(why, 200, how, a);
    va_end(a);
    return 0;
}

static int copy(Part *to, const void *at, size_t n) {
    if (!n || to->at) return 0;
    to->at = malloc(n);
    if (!to->at) return 0;
    memcpy(to->at, at, n);
    to->n = n;
    return 1;
}

/* Room for a picture. The sides stay below 2^31 over four bytes, as all of the libraries want it. */
static int room(Got *g, uint64_t w, uint64_t h) {
    if (!w || !h || w > 0x10000000 || h > 0x10000000 ) return no(g->why, "it says it is %llu by %llu pixels", (unsigned long long)w, (unsigned long long)h);
    if (w * h > g->most / (g->deep == 2 ? 4 : 1)) return no(g->why, "it says it is %llu by %llu pixels, and there isn't enough memory for that", (unsigned long long)w, (unsigned long long)h);
    g->w = (uint32_t)w;
    g->h = (uint32_t)h;
    g->px = malloc((size_t)w * h * (g->deep == 2 ? 16 : g->deep ? 8 : 4));
    return g->px ? 1 : no(g->why, "there is not enough memory for %llu by %llu pixels", (unsigned long long)w, (unsigned long long)h);
}

/* The same, 16 bits each. */
static void unweaken16(uint16_t *px, size_t n) {
    for (; n--; px += 4) {
        uint32_t a = px[3];
        for (int i = 0; i < 3; i++) {
            uint32_t v = a ? ((uint32_t)px[i] * 65535 + a / 2) / a : 0;
            px[i] = (uint16_t)(v > 65535 ? 65535 : v);
        }
    }
}

/* From colors that were already weakened by how much they cover. */
static void unweaken(uint8_t *px, size_t n) {
    for (; n--; px += 4) {
        unsigned a = px[3];
        if (a == 255) continue;
        for (int k = 0; k < 3; k++) {
            unsigned v = a ? (px[k] * 255u + a / 2) / a : 0;
            px[k] = v > 255 ? 255 : (uint8_t)v;
        }
    }
}

/* Without the fourth of each four bytes. */
static uint8_t *three(const Give *g) {
    size_t n = (size_t)g->w * g->h;
    uint8_t *rgb = malloc(n * 3);
    if (rgb)
        for (size_t i = 0; i < n; i++) memcpy(rgb + 3 * i, g->px + 4 * i, 3);
    return rgb;
}

void native_free(void *p) { free(p); }

/* ---- WebP ---- */

int native_webp_read(const uint8_t *data, size_t n, Got *g) {
    WebPBitstreamFeatures f;
    if (WebPGetFeatures(data, n, &f) != VP8_STATUS_OK) return no(g->why, "the file is damaged");
    WebPData all = {data, n};
    WebPDemuxer *d = WebPDemux(&all);
    g->pages = 1;
    if (d) {
        WebPChunkIterator c;
        if (WebPDemuxGetChunk(d, "ICCP", 1, &c)) copy(&g->icc, c.chunk.bytes, c.chunk.size), WebPDemuxReleaseChunkIterator(&c);
        if (WebPDemuxGetChunk(d, "EXIF", 1, &c)) copy(&g->exif, c.chunk.bytes, c.chunk.size), WebPDemuxReleaseChunkIterator(&c);
        if (WebPDemuxGetChunk(d, "XMP ", 1, &c)) copy(&g->xmp, c.chunk.bytes, c.chunk.size), WebPDemuxReleaseChunkIterator(&c);
        if (f.has_animation) g->pages = WebPDemuxGetI(d, WEBP_FF_FRAME_COUNT);
        WebPDemuxDelete(d);
    }
    if (f.has_animation) {
        WebPAnimDecoderOptions o;
        WebPAnimDecoderOptionsInit(&o);
        o.color_mode = MODE_RGBA;
        o.use_threads = 1;
        WebPAnimDecoder *a = WebPAnimDecoderNew(&all, &o);
        WebPAnimInfo i;
        uint8_t *px;
        int when;
        int ok = a && WebPAnimDecoderGetInfo(a, &i) && WebPAnimDecoderGetNext(a, &px, &when);
        ok = ok ? room(g, i.canvas_width, i.canvas_height) : no(g->why, "the file is damaged");
        if (ok) memcpy(g->px, px, (size_t)g->w * g->h * 4);
        WebPAnimDecoderDelete(a);
        return ok;
    }
    if (!room(g, f.width, f.height)) return 0;
    WebPDecoderConfig c;
    WebPInitDecoderConfig(&c);
    c.options.use_threads = 1;
    c.output.colorspace = MODE_RGBA;
    c.output.is_external_memory = 1;
    c.output.u.RGBA.rgba = g->px;
    c.output.u.RGBA.stride = (int)g->w * 4;
    c.output.u.RGBA.size = (size_t)g->w * g->h * 4;
    return WebPDecode(data, n, &c) == VP8_STATUS_OK ? 1 : no(g->why, "the file is damaged");
}

static int webp_goes_on(int percent, const WebPPicture *p) {
    (void)percent;
    return !*((const Give *)p->user_data)->stop;
}

int native_webp_write(const Give *g, Part *out, char *why) {
    static const WebPPreset presets[] = {WEBP_PRESET_DEFAULT, WEBP_PRESET_PHOTO, WEBP_PRESET_PICTURE, WEBP_PRESET_DRAWING, WEBP_PRESET_ICON, WEBP_PRESET_TEXT};
    WebPConfig c;
    WebPPicture p;
    int preset = g->preset >= 0 && g->preset < 6 ? g->preset : 0;
    if (!WebPConfigPreset(&c, presets[preset], (float)g->quality) || !WebPPictureInit(&p)) return no(why, "WebP could not start");
    c.method = g->effort;
    c.thread_level = 1;
    c.lossless = g->lossless;
    /* Colors are kept at half the size. Where there are lines and not a photo, that is done with more care. */
    c.use_sharp_yuv = !g->lossless && preset >= 3;
    if (g->lossless) c.quality = g->effort >= 6 ? 100 : 75;
    p.width = (int)g->w;
    p.height = (int)g->h;
    p.use_argb = g->lossless || c.use_sharp_yuv;
    p.progress_hook = webp_goes_on;
    p.user_data = (void *)g;
    WebPMemoryWriter w;
    WebPMemoryWriterInit(&w);
    p.writer = WebPMemoryWrite;
    p.custom_ptr = &w;
    int ok = (g->clear ? WebPPictureImportRGBA : WebPPictureImportRGBX)(&p, g->px, (int)g->w * 4) && WebPEncode(&c, &p);
    if (!ok) no(why, p.error_code == VP8_ENC_ERROR_BAD_DIMENSION ? "a WebP file can be 16383 pixels wide and high at most" : "WebP gave up (%d)", p.error_code);
    WebPPictureFree(&p);
    if (ok && (g->icc.n || g->exif.n || g->xmp.n)) {
        WebPData one = {w.mem, w.size}, all = {0};
        WebPMux *m = WebPMuxCreate(&one, 0);
        const struct { const char *name; Part part; } add[] = {{"ICCP", g->icc}, {"EXIF", g->exif}, {"XMP ", g->xmp}};
        for (int i = 0; m && i < 3; i++) {
            WebPData d = {add[i].part.at, add[i].part.n};
            if (d.size) WebPMuxSetChunk(m, add[i].name, &d, 0);
        }
        ok = m && WebPMuxAssemble(m, &all) == WEBP_MUX_OK;
        if (ok) ok = copy(out, all.bytes, all.size);
        if (!ok) no(why, "WebP could not put the file together");
        WebPDataClear(&all);
        WebPMuxDelete(m);
    } else if (ok) {
        ok = copy(out, w.mem, w.size);
    }
    WebPMemoryWriterClear(&w);
    return ok;
}

/* ---- AVIF and HEIC ---- */

static int heif_no(char *why, struct heif_error e) {
    if (e.code == heif_error_Unsupported_filetype || e.subcode == heif_suberror_Unsupported_codec) return no(why, "the part of libheif for this kind of file is not installed");
    return no(why, "%s", e.message && *e.message ? e.message : "the file is damaged");
}

int native_heif_read(const uint8_t *data, size_t n, Got *g) {
    /* Looks for the parts that can read and write, the first time. They stay. */
    heif_init(NULL);
    struct heif_context *c = heif_context_alloc();
    struct heif_image_handle *h = NULL;
    struct heif_track *t = NULL;
    struct heif_image *img = NULL;
    int ok = 0, weak = 0;
    struct heif_decoding_options *o = heif_decoding_options_alloc();
    struct heif_color_profile_nclx *nclx = NULL;
    o->convert_hdr_to_8bit = 1;
    struct heif_error e = heif_context_read_from_memory_without_copy(c, data, n, NULL);
    if (e.code) {
        heif_no(g->why, e);
        goto out;
    }
    g->pages = heif_context_get_number_of_top_level_images(c);
    e = heif_context_get_primary_image_handle(c, &h);
    if (!e.code) {
        size_t icc = heif_image_handle_get_raw_color_profile_size(h);
        if (icc && (g->icc.at = malloc(icc)) && !heif_image_handle_get_raw_color_profile(h, g->icc.at).code) g->icc.n = icc;
        /* Without a profile, its colours by number. HDR is read in all its steps, to be brought down. */
        if (!g->icc.n && !heif_image_handle_get_nclx_color_profile(h, &nclx).code && nclx) {
            g->primaries = (uint8_t)nclx->color_primaries;
            g->transfer = (uint8_t)nclx->transfer_characteristics;
        }
        g->deep = (g->transfer == 16 || g->transfer == 18) && heif_image_handle_get_luma_bits_per_pixel(h) > 8;
        o->convert_hdr_to_8bit = !g->deep;
        e = heif_decode_image(h, &img, heif_colorspace_RGB, g->deep ? heif_chroma_interleaved_RRGGBBAA_LE : heif_chroma_interleaved_RGBA, o);
        weak = heif_image_handle_is_premultiplied_alpha(h);
        heif_item_id ids[16];
        int many = heif_image_handle_get_list_of_metadata_block_IDs(h, NULL, ids, 16);
        for (int i = 0; i < many; i++) {
            const char *type = heif_image_handle_get_metadata_type(h, ids[i]), *what = heif_image_handle_get_metadata_content_type(h, ids[i]);
            int exif = type && !strcmp(type, "Exif"), xmp = type && !strcmp(type, "mime") && what && !strcmp(what, "application/rdf+xml");
            size_t size = heif_image_handle_get_metadata_size(h, ids[i]);
            uint8_t *d = (exif || xmp) && size ? malloc(size) : NULL;
            if (d && !heif_image_handle_get_metadata(h, ids[i], d).code) {
                /* Before the camera's notes stands how far off they begin. */
                size_t skip = exif && size > 4 ? 4 + ((size_t)d[0] << 24 | d[1] << 16 | d[2] << 8 | d[3]) : 0;
                if (skip < size) copy(exif ? &g->exif : &g->xmp, d + skip, size - skip);
            }
            free(d);
        }
    }
    if (heif_context_has_sequence(c)) {
        g->pages = g->pages < 2 ? 2 : g->pages;
        /* An animation that has no picture of its own: its first frame. */
        if (!img && (t = heif_context_get_track(c, 0))) e = heif_track_decode_next_image(t, &img, heif_colorspace_RGB, g->deep ? heif_chroma_interleaved_RRGGBBAA_LE : heif_chroma_interleaved_RGBA, o);
    }
    if (e.code || !img) {
        heif_no(g->why, e);
        goto out;
    }
    size_t stride;
    const uint8_t *px = heif_image_get_plane_readonly2(img, heif_channel_interleaved, &stride);
    if (!px || !room(g, heif_image_get_primary_width(img), heif_image_get_primary_height(img))) goto out;
    if (g->deep) {
        /* Little endian, as many steps as the file has: made 16 bits. */
        int bits = heif_image_get_bits_per_pixel_range(img, heif_channel_interleaved);
        uint32_t top = bits > 0 && bits < 16 ? (1u << bits) - 1 : 65535;
        uint16_t *to = (uint16_t *)g->px;
        for (size_t y = 0; y < g->h; y++) {
            const uint8_t *row = px + y * stride;
            for (size_t i = 0; i < (size_t)g->w * 4; i++) {
                uint32_t v = row[2 * i] | (uint32_t)row[2 * i + 1] << 8;
                *to++ = (uint16_t)((v > top ? top : v) * 65535 / top);
            }
        }
        if (weak) unweaken16((uint16_t *)g->px, (size_t)g->w * g->h);
        if (heif_image_has_content_light_level(img)) {
            struct heif_content_light_level l;
            heif_image_get_content_light_level(img, &l);
            g->peak = l.max_content_light_level;
        }
        if (!g->peak && heif_image_has_mastering_display_colour_volume(img)) {
            struct heif_mastering_display_colour_volume m;
            heif_image_get_mastering_display_colour_volume(img, &m);
            g->peak = m.max_display_mastering_luminance / 10000.0;
        }
    } else {
        for (size_t y = 0; y < g->h; y++) memcpy(g->px + y * g->w * 4, px + y * stride, (size_t)g->w * 4);
        if (weak) unweaken(g->px, (size_t)g->w * g->h);
    }
    ok = 1;
out:
    heif_image_release(img);
    if (nclx) heif_nclx_color_profile_free(nclx);
    if (t) heif_track_release(t);
    heif_image_handle_release(h);
    heif_decoding_options_free(o);
    heif_context_free(c);
    return ok;
}

static struct heif_error heif_put(struct heif_context *c, const void *data, size_t n, void *out) {
    (void)c;
    struct heif_error e = {heif_error_Ok, heif_suberror_Unspecified, ""};
    if (!copy(out, data, n)) e.code = heif_error_Memory_allocation_error, e.message = "there is not enough memory";
    return e;
}

/* `av1`: AVIF, and else HEIC. */
int native_heif_write(const Give *g, int av1, Part *out, char *why) {
    heif_init(NULL);
    struct heif_context *c = heif_context_alloc();
    struct heif_encoder *enc = NULL;
    struct heif_image *img = NULL;
    struct heif_image_handle *h = NULL;
    struct heif_encoding_options *o = heif_encoding_options_alloc();
    struct heif_color_profile_nclx *space = heif_nclx_color_profile_alloc();
    int ok = 0;
    struct heif_error e = heif_context_get_encoder_for_format(c, av1 ? heif_compression_AV1 : heif_compression_HEVC, &enc);
    if (e.code) {
        no(why, "the part of libheif that writes these files (%s) is not installed", av1 ? "libheif-plugin-aomenc" : "libheif-plugin-x265");
        goto out;
    }
    int chroma = g->lossless ? 444 : g->chroma;
    char name[8];
    snprintf(name, sizeof name, "%d", chroma);
    heif_encoder_set_parameter_string(enc, "chroma", name);
    if (g->lossless) heif_encoder_set_lossless(enc, 1);
    else {
        /* 90 is as good as 85 of an AVIF. x265's own 90 is nearly without loss, and five times the size. */
        int q = av1 ? g->quality : g->quality <= 90 ? g->quality * 65 / 90 : 65 + (g->quality - 90) * 7 / 2;
        heif_encoder_set_lossless(enc, 0);
        heif_encoder_set_lossy_quality(enc, q);
    }
    if (av1) {
        heif_encoder_set_parameter_integer(enc, "speed", g->effort);
        heif_encoder_set_parameter_integer(enc, "alpha-quality", g->quality);
        heif_encoder_set_parameter_boolean(enc, "lossless-alpha", g->lossless || g->lossless_alpha);
    } else {
        heif_encoder_set_parameter_string(enc, "preset", "medium");
    }
    e = heif_image_create((int)g->w, (int)g->h, heif_colorspace_RGB, g->clear ? heif_chroma_interleaved_RGBA : heif_chroma_interleaved_RGB, &img);
    if (!e.code) e = heif_image_add_plane_safe(img, heif_channel_interleaved, (int)g->w, (int)g->h, 8, NULL);
    if (e.code) {
        heif_no(why, e);
        goto out;
    }
    size_t stride;
    uint8_t *px = heif_image_get_plane2(img, heif_channel_interleaved, &stride);
    for (size_t y = 0; y < g->h; y++) {
        const uint8_t *from = g->px + y * g->w * 4;
        uint8_t *to = px + y * stride;
        if (g->clear) memcpy(to, from, (size_t)g->w * 4);
        else
            for (size_t x = 0; x < g->w; x++) memcpy(to + 3 * x, from + 4 * x, 3);
    }
    /* The numbers of sRGB, and how the colors became brightness and two differences; without loss they stay as they are. */
    space->color_primaries = heif_color_primaries_ITU_R_BT_709_5;
    space->transfer_characteristics = heif_transfer_characteristic_IEC_61966_2_1;
    space->matrix_coefficients = g->lossless ? heif_matrix_coefficients_RGB_GBR : heif_matrix_coefficients_ITU_R_BT_601_6;
    space->full_range_flag = 1;
    o->output_nclx_profile = space;
    if (g->icc.n) {
        heif_image_set_raw_color_profile(img, "prof", g->icc.at, g->icc.n);
        /* The profile says what the colors are; the numbers are still needed for how they were taken apart. */
        o->save_two_colr_boxes_when_ICC_and_nclx_available = 1;
    }
    if (*g->stop) goto out;
    e = heif_context_encode_image(c, img, enc, o, &h);
    if (!e.code && g->exif.n) e = heif_context_add_exif_metadata(c, h, g->exif.at, (int)g->exif.n);
    if (!e.code && g->xmp.n) e = heif_context_add_XMP_metadata(c, h, g->xmp.at, (int)g->xmp.n);
    struct heif_writer w = {1, heif_put};
    if (!e.code) e = heif_context_write(c, &w, out);
    ok = e.code ? heif_no(why, e) : 1;
out:
    heif_image_handle_release(h);
    heif_image_release(img);
    heif_encoder_release(enc);
    heif_nclx_color_profile_free(space);
    heif_encoding_options_free(o);
    heif_context_free(c);
    return ok;
}

/* ---- JPEG XL ---- */

/* Whether the picture was squeezed (XYB, as every lossy one is) from a profile JPEG XL has no name
 * for. libjxl then gives it back as linear sRGB, which in 8 bits has too few steps for the dark; it is
 * turned back into its own profile instead, which needs libjxl's colour engine set before the
 * decoding starts. Only the header is read here. */
static int jxl_own_profile(const uint8_t *data, size_t n) {
    JxlDecoder *d = JxlDecoderCreate(NULL);
    JxlBasicInfo info = {0};
    JxlColorEncoding e;
    int own = 0;
    if (!d || JxlDecoderSubscribeEvents(d, JXL_DEC_BASIC_INFO | JXL_DEC_COLOR_ENCODING)) goto out;
    JxlDecoderSetInput(d, data, n);
    JxlDecoderCloseInput(d);
    for (;;) {
        JxlDecoderStatus s = JxlDecoderProcessInput(d);
        if (s == JXL_DEC_BASIC_INFO) {
            if (JxlDecoderGetBasicInfo(d, &info)) break;
        } else if (s == JXL_DEC_COLOR_ENCODING) {
            own = !info.uses_original_profile && JxlDecoderGetColorAsEncodedProfile(d, JXL_COLOR_PROFILE_TARGET_ORIGINAL, &e) != JXL_DEC_SUCCESS;
            break;
        } else
            break;
    }
out:
    if (d) JxlDecoderDestroy(d);
    return own;
}

int native_jxl_read(const uint8_t *data, size_t n, Got *g) {
    int own = jxl_own_profile(data, n);
    JxlDecoder *d = JxlDecoderCreate(NULL);
    void *many = JxlThreadParallelRunnerCreate(NULL, JxlThreadParallelRunnerDefaultNumWorkerThreads());
    JxlBasicInfo info = {0};
    JxlPixelFormat f = {4, JXL_TYPE_UINT8, JXL_NATIVE_ENDIAN, 0};
    Part *box = NULL;
    size_t had = 0;
    int ok = 0;
    g->pages = 1;
    if (!d || JxlDecoderSetParallelRunner(d, JxlThreadParallelRunner, many) || JxlDecoderSubscribeEvents(d, JXL_DEC_BASIC_INFO | JXL_DEC_COLOR_ENCODING | JXL_DEC_FULL_IMAGE | JXL_DEC_BOX) || (own && JxlDecoderSetCms(d, *JxlGetDefaultCms()))) {
        no(g->why, "JPEG XL could not start");
        goto out;
    }
    JxlDecoderSetUnpremultiplyAlpha(d, JXL_TRUE);
    JxlDecoderSetDecompressBoxes(d, JXL_TRUE);
    JxlDecoderSetInput(d, data, n);
    JxlDecoderCloseInput(d);
    for (;;) {
        JxlDecoderStatus s = JxlDecoderProcessInput(d);
        if (box && s != JXL_DEC_BOX_NEED_MORE_OUTPUT) {
            box->n = box->n - JxlDecoderReleaseBoxBuffer(d);
            box = NULL;
        }
        if (s == JXL_DEC_BASIC_INFO) {
            if (JxlDecoderGetBasicInfo(d, &info)) break;
            if (info.have_animation) g->pages = 2;
        } else if (s == JXL_DEC_COLOR_ENCODING) {
            JxlColorEncoding e;
            int plain = 0;
            size_t icc = 0;
            if (own) {
                if (JxlDecoderGetICCProfileSize(d, JXL_COLOR_PROFILE_TARGET_ORIGINAL, &icc) || !icc || !(g->icc.at = malloc(icc)) || JxlDecoderGetColorAsICCProfile(d, JXL_COLOR_PROFILE_TARGET_ORIGINAL, g->icc.at, icc) || JxlDecoderSetOutputColorProfile(d, NULL, g->icc.at, icc)) {
                    no(g->why, "JPEG XL could not give the picture in its own colour profile");
                    break;
                }
                g->icc.n = icc;
            } else if (!JxlDecoderGetColorAsEncodedProfile(d, JXL_COLOR_PROFILE_TARGET_DATA, &e)) {
                int hdr = e.transfer_function == JXL_TRANSFER_FUNCTION_PQ || e.transfer_function == JXL_TRANSFER_FUNCTION_HLG;
                /* The numbers of H.273 for the colours it has room for; a grey one is any of them. */
                int prim = e.color_space == JXL_COLOR_SPACE_GRAY ? 9 : e.white_point != JXL_WHITE_POINT_D65 ? 0 : e.primaries == JXL_PRIMARIES_2100 ? 9 : e.primaries == JXL_PRIMARIES_P3 ? 12 : e.primaries == JXL_PRIMARIES_SRGB ? 1 : 0;
                if (hdr && prim) {
                    /* Brighter than a screen usually is: read in all its steps, to be brought down. */
                    g->primaries = (uint8_t)prim;
                    g->transfer = e.transfer_function == JXL_TRANSFER_FUNCTION_PQ ? 16 : 18;
                    g->deep = 1;
                    g->peak = info.intensity_target;
                    f.data_type = JXL_TYPE_UINT16;
                    plain = 1;
                } else if (hdr) {
                    /* Colours it has no number for: libjxl brings it down itself. */
                    JxlColorEncodingSetToSRGB(&e, JXL_FALSE);
                    JxlDecoderSetPreferredColorProfile(d, &e);
                    JxlDecoderSetDesiredIntensityTarget(d, 255);
                    plain = 1;
                } else
                    plain = e.transfer_function == JXL_TRANSFER_FUNCTION_SRGB && e.white_point == JXL_WHITE_POINT_D65 && (e.color_space == JXL_COLOR_SPACE_GRAY || e.primaries == JXL_PRIMARIES_SRGB);
            }
            if (!own && !plain && !JxlDecoderGetICCProfileSize(d, JXL_COLOR_PROFILE_TARGET_DATA, &icc) && icc && (g->icc.at = malloc(icc)) && !JxlDecoderGetColorAsICCProfile(d, JXL_COLOR_PROFILE_TARGET_DATA, g->icc.at, icc)) g->icc.n = icc;
        } else if (s == JXL_DEC_NEED_IMAGE_OUT_BUFFER) {
            /* The second one of an animation: that is not wanted. */
            if (ok) break;
            size_t size;
            if (!g->px && !room(g, info.xsize, info.ysize)) break;
            if (JxlDecoderImageOutBufferSize(d, &f, &size) || size > (size_t)g->w * g->h * (g->deep ? 8 : 4) || JxlDecoderSetImageOutBuffer(d, &f, g->px, size)) break;
        } else if (s == JXL_DEC_FULL_IMAGE) {
            ok = 1;
        } else if (s == JXL_DEC_BOX) {
            JxlBoxType type;
            if (JxlDecoderGetBoxType(d, type, JXL_TRUE)) break;
            box = !memcmp(type, "Exif", 4) ? &g->exif : !memcmp(type, "xml ", 4) ? &g->xmp : NULL;
            if (box && box->at) box = NULL;
            if (box) {
                box->n = 1 << 16;
                box->at = malloc(box->n);
                if (!box->at || JxlDecoderSetBoxBuffer(d, box->at, box->n)) {
                    box->n = 0;
                    break;
                }
            }
        } else if (s == JXL_DEC_BOX_NEED_MORE_OUTPUT && box) {
            had = box->n - JxlDecoderReleaseBoxBuffer(d);
            uint8_t *more = box->n > (size_t)1 << 28 ? NULL : realloc(box->at, box->n * 2);
            if (!more) {
                box->n = had;
                break;
            }
            box->at = more;
            box->n *= 2;
            /* What is released starts over: only the rest is asked for, and counted from there. */
            if (JxlDecoderSetBoxBuffer(d, box->at + had, box->n - had)) break;
        } else {
            break; /* Done, or damaged. */
        }
    }
    if (!ok && !*g->why) no(g->why, "the file is damaged");
    if (g->exif.n > 4) {
        size_t skip = 4 + ((size_t)g->exif.at[0] << 24 | g->exif.at[1] << 16 | g->exif.at[2] << 8 | g->exif.at[3]);
        g->exif.n = skip < g->exif.n ? g->exif.n - skip : 0;
        memmove(g->exif.at, g->exif.at + (g->exif.n ? skip : 0), g->exif.n);
    }
out:
    if (many) JxlThreadParallelRunnerDestroy(many);
    if (d) JxlDecoderDestroy(d);
    return ok;
}

int native_jxl_write(const Give *g, Part *out, char *why) {
    JxlEncoder *e = JxlEncoderCreate(NULL);
    void *many = JxlThreadParallelRunnerCreate(NULL, JxlThreadParallelRunnerDefaultNumWorkerThreads());
    uint8_t *rgb = NULL, *exif = NULL;
    int ok = 0;
    JxlBasicInfo info;
    JxlColorEncoding srgb;
    JxlEncoderInitBasicInfo(&info);
    info.xsize = g->w;
    info.ysize = g->h;
    info.bits_per_sample = 8;
    info.num_color_channels = 3;
    info.num_extra_channels = info.alpha_bits = 0;
    if (g->clear) info.num_extra_channels = 1, info.alpha_bits = 8;
    info.uses_original_profile = g->lossless ? JXL_TRUE : JXL_FALSE;
    if (!e || JxlEncoderSetParallelRunner(e, JxlThreadParallelRunner, many)) goto out;
    int notes = g->exif.n || g->xmp.n;
    if (notes && JxlEncoderUseBoxes(e)) goto out;
    if (JxlEncoderSetBasicInfo(e, &info)) goto out;
    JxlColorEncodingSetToSRGB(&srgb, JXL_FALSE);
    if (!g->icc.n || JxlEncoderSetICCProfile(e, g->icc.at, g->icc.n)) {
        if (JxlEncoderSetColorEncoding(e, &srgb)) goto out;
    }
    JxlEncoderFrameSettings *s = JxlEncoderFrameSettingsCreate(e, NULL);
    JxlEncoderFrameSettingsSetOption(s, JXL_ENC_FRAME_SETTING_EFFORT, g->effort);
    if (g->lossless ? JxlEncoderSetFrameLossless(s, JXL_TRUE) : JxlEncoderSetFrameDistance(s, JxlEncoderDistanceFromQuality((float)g->quality))) goto out;
    if (g->clear) JxlEncoderSetExtraChannelDistance(s, 0, 0);
    if (g->exif.n) {
        exif = malloc(g->exif.n + 4);
        if (!exif) goto out;
        memset(exif, 0, 4);
        memcpy(exif + 4, g->exif.at, g->exif.n);
        if (JxlEncoderAddBox(e, "Exif", exif, g->exif.n + 4, JXL_FALSE)) goto out;
    }
    if (g->xmp.n && JxlEncoderAddBox(e, "xml ", g->xmp.at, g->xmp.n, JXL_FALSE)) goto out;
    if (notes) JxlEncoderCloseBoxes(e);
    JxlPixelFormat f = {g->clear ? 4 : 3, JXL_TYPE_UINT8, JXL_NATIVE_ENDIAN, 0};
    size_t size = (size_t)g->w * g->h * f.num_channels;
    if (!g->clear && !(rgb = three(g))) goto out;
    if (JxlEncoderAddImageFrame(s, &f, g->clear ? g->px : rgb, size)) goto out;
    JxlEncoderCloseInput(e);
    size_t have = 1 << 20, at = 0;
    out->at = malloc(have);
    while (out->at && !*g->stop) {
        uint8_t *next = out->at + at;
        size_t left = have - at;
        JxlEncoderStatus st = JxlEncoderProcessOutput(e, &next, &left);
        at = (size_t)(next - out->at);
        if (st == JXL_ENC_SUCCESS) {
            out->n = at;
            ok = 1;
            break;
        }
        if (st != JXL_ENC_NEED_MORE_OUTPUT) break;
        uint8_t *more = realloc(out->at, have *= 2);
        if (!more) break;
        out->at = more;
    }
out:
    if (!ok) no(why, "JPEG XL gave up (%d)", e ? (int)JxlEncoderGetError(e) : -1);
    free(rgb);
    free(exif);
    if (many) JxlThreadParallelRunnerDestroy(many);
    if (e) JxlEncoderDestroy(e);
    return ok;
}

/* ---- TIFF ---- */

typedef struct {
    const uint8_t *data;
    uint64_t n, at;
    char *why;
} File;

static tmsize_t tiff_read(thandle_t h, void *to, tmsize_t n) {
    File *f = h;
    uint64_t left = f->at < f->n ? f->n - f->at : 0;
    if ((uint64_t)n > left) n = (tmsize_t)left;
    memcpy(to, f->data + f->at, (size_t)n);
    f->at += (uint64_t)n;
    return n;
}

static tmsize_t tiff_write(thandle_t h, void *from, tmsize_t n) {
    (void)h, (void)from, (void)n;
    return 0;
}

static toff_t tiff_seek(thandle_t h, toff_t to, int from) {
    File *f = h;
    f->at = from == SEEK_SET ? to : from == SEEK_CUR ? f->at + to : f->n + to;
    return f->at;
}

static int tiff_close(thandle_t h) {
    (void)h;
    return 0;
}

static toff_t tiff_size(thandle_t h) { return ((File *)h)->n; }

static int tiff_map(thandle_t h, void **at, toff_t *n) {
    File *f = h;
    *at = (void *)f->data;
    *n = f->n;
    return 1;
}

static void tiff_unmap(thandle_t h, void *at, toff_t n) { (void)h, (void)at, (void)n; }

static int tiff_says(TIFF *t, void *why, const char *where, const char *how, va_list a) {
    (void)t, (void)where;
    if (!*(char *)why) vsnprintf(why, 200, how, a);
    return 1;
}

static int tiff_warns(TIFF *t, void *why, const char *where, const char *how, va_list a) {
    (void)t, (void)why, (void)where, (void)how, (void)a;
    return 1;
}

/* What covers only in part, as it is in the file. libtiff's own way weakens the colors by it first. */
static int tiff_rows(TIFF *t, Got *g, int colors, int samples, int bits) {
    uint16_t plan = PLANARCONFIG_CONTIG;
    TIFFGetFieldDefaulted(t, TIFFTAG_PLANARCONFIG, &plan);
    size_t line = (size_t)TIFFScanlineSize64(t), step = (size_t)bits / 8, apart = plan == PLANARCONFIG_CONTIG ? (size_t)samples * step : step;
    if (line < (size_t)g->w * apart) return 0;
    uint8_t *row = malloc(line);
    if (!row) return 0;
    int ok = 1;
    for (int k = 0; ok && k < (plan == PLANARCONFIG_CONTIG ? 1 : colors + 1); k++)
        for (uint32_t y = 0; y < g->h; y++) {
            if (TIFFReadScanline(t, row, y, (uint16_t)k) < 0) {
                /* What was there so far is better than nothing. */
                ok = y > 0 || k > 0;
                memset(row, 0, line);
            }
            uint8_t *to = g->px + (size_t)y * g->w * 4;
            for (size_t x = 0; x < g->w; x++)
                for (int c = plan == PLANARCONFIG_CONTIG ? 0 : k; c <= (plan == PLANARCONFIG_CONTIG ? colors : k); c++) {
                    const uint8_t *from = row + x * apart + (plan == PLANARCONFIG_CONTIG ? (size_t)c * step : 0);
                    unsigned v = bits == 8 ? *from : (*(const uint16_t *)from * 255u + 32767) / 65535;
                    if (c == colors) to[4 * x + 3] = (uint8_t)v;
                    else if (colors == 3) to[4 * x + (size_t)c] = (uint8_t)v;
                    else to[4 * x] = to[4 * x + 1] = to[4 * x + 2] = (uint8_t)v;
                }
        }
    free(row);
    return ok;
}

/* A half float (16 bits), as a float. */
static float tiff_half(uint16_t h) {
    uint32_t s = (uint32_t)(h >> 15) << 31, e = (h >> 10) & 31u, m = h & 1023u, f;
    if (!e) {
        float v = ldexpf((float)m, -24);
        return s ? -v : v;
    }
    f = e == 31 ? s | 0x7f800000u | m << 13 : s | (e + 112) << 23 | m << 13;
    float v;
    memcpy(&v, &f, 4);
    return v;
}

/* From light in sRGB's colours to light in Display P3's. */
static const double into_p3[3][3] = {{0.8224621, 0.1775380, 0}, {0.0331941, 0.9668058, 0}, {0.0170827, 0.0723974, 0.9105199}};

/* Light (0 to 1) in the sRGB curve, as 8 bits. */
static uint8_t tiff_encode(double v) {
    if (!(v > 0)) return 0;
    if (v >= 1) return 255;
    double e = v <= 0.0031308 ? 12.92 * v : 1.055 * pow(v, 1 / 2.4) - 0.055;
    return (uint8_t)lround(e * 255);
}

/* Samples of 32 bits, or floats of 16 or 32, as Paint.NET opens them: floats are light, as Windows
 * takes them (scRGB, which may go past 1). 32-bit floats become Display P3 (the picture then has its
 * profile), half floats sRGB, past what each holds clipped; colours weakened by how much they cover
 * are made whole first, in light. Measured against Paint.NET 5.2.1, 12/20. Where the file has a
 * profile of its own the numbers are taken as that profile's, and 32-bit integers as ordinary
 * colours (Paint.NET makes nothing sensible of those). Read a strip or a row of tiles at a time,
 * every plane of it, as a colour needs all its samples at once. */
static int tiff_wide(TIFF *t, Got *g, int colors, int samples, int bits, int form, int alpha, int whole, int own) {
    const double(*p3)[3] = into_p3;
    uint16_t plan = PLANARCONFIG_CONTIG;
    TIFFGetFieldDefaulted(t, TIFFTAG_PLANARCONFIG, &plan);
    int planes = plan == PLANARCONFIG_CONTIG ? 1 : samples, tiled = TIFFIsTiled(t);
    size_t step = (size_t)bits / 8, apart = planes == 1 ? (size_t)samples * step : step;
    uint32_t tw = 0, th = 0, rows = 0;
    if (tiled) {
        TIFFGetField(t, TIFFTAG_TILEWIDTH, &tw);
        TIFFGetField(t, TIFFTAG_TILELENGTH, &th);
        if (!tw || !th) return no(g->why, "the file is damaged");
        rows = th;
    } else {
        TIFFGetFieldDefaulted(t, TIFFTAG_ROWSPERSTRIP, &rows);
        if (!rows || rows > g->h) rows = g->h;
    }
    /* A band of rows, each plane of it, a row being the whole picture wide. */
    size_t line = (size_t)g->w * apart, piece = tiled ? (size_t)TIFFTileSize64(t) : (size_t)TIFFStripSize64(t);
    uint8_t *band = malloc(line * rows * (size_t)planes), *tile = tiled ? malloc(piece) : NULL;
    if (!band || (tiled && !tile)) {
        free(band);
        return no(g->why, "there is not enough memory for it");
    }
    int ok = 1, p3_ = (form == SAMPLEFORMAT_IEEEFP && bits == 32) && !own;
    if (p3_) g->primaries = 12, g->transfer = 13;
    for (uint32_t y0 = 0; ok && y0 < g->h; y0 += rows) {
        uint32_t n = g->h - y0 < rows ? g->h - y0 : rows;
        int bad = 0;
        for (int k = 0; k < planes; k++) {
            uint8_t *to = band + (size_t)k * line * rows;
            if (!tiled) {
                if (TIFFReadEncodedStrip(t, TIFFComputeStrip(t, y0, (uint16_t)k), to, (tmsize_t)(line * n)) < (tmsize_t)(line * n)) bad = 1;
                continue;
            }
            for (uint32_t x0 = 0; x0 < g->w; x0 += tw) {
                if (TIFFReadEncodedTile(t, TIFFComputeTile(t, x0, y0, 0, (uint16_t)k), tile, (tmsize_t)piece) < 0) bad = 1;
                size_t wide = (size_t)(g->w - x0 < tw ? g->w - x0 : tw) * apart;
                for (uint32_t y = 0; y < n; y++) memcpy(to + y * line + (size_t)x0 * apart, tile + (size_t)y * tw * apart, wide);
            }
        }
        if (bad) {
            /* What was there so far is better than nothing. */
            ok = y0 > 0;
            break;
        }
        for (uint32_t y = 0; y < n; y++) {
            uint8_t *out = g->px + (size_t)(y0 + y) * g->w * 4;
            for (size_t x = 0; x < g->w; x++) {
                double v[5] = {0, 0, 0, 1, 1};
                for (int c = 0; c < samples && c < 5; c++) {
                    const uint8_t *at = band + (planes == 1 ? (size_t)y * line + x * apart + (size_t)c * step : ((size_t)c * rows + y) * line + x * step);
                    if (form == SAMPLEFORMAT_IEEEFP && bits == 32) {
                        float f;
                        memcpy(&f, at, 4);
                        v[c] = f;
                    } else if (form == SAMPLEFORMAT_IEEEFP) {
                        uint16_t h;
                        memcpy(&h, at, 2);
                        v[c] = tiff_half(h);
                    } else {
                        uint32_t u;
                        memcpy(&u, at, 4);
                        v[c] = u / 4294967295.0;
                    }
                    if (isnan(v[c])) v[c] = 0;
                }
                double rgb[3] = {v[0], colors == 3 ? v[1] : v[0], colors == 3 ? v[2] : v[0]};
                double a = alpha ? v[colors] : 1;
                a = a < 0 ? 0 : a > 1 ? 1 : a;
                if (whole && a > 0 && a < 1)
                    for (int c = 0; c < 3; c++) rgb[c] /= a;
                for (int c = 0; c < 3; c++) {
                    /* Grey is the same grey in Display P3. */
                    double l = p3_ && colors == 3 ? p3[c][0] * rgb[0] + p3[c][1] * rgb[1] + p3[c][2] * rgb[2] : rgb[c];
                    out[4 * x + (size_t)c] = form == SAMPLEFORMAT_IEEEFP && !own ? tiff_encode(l) : (uint8_t)lround((l < 0 ? 0 : l > 1 ? 1 : l) * 255);
                }
                out[4 * x + 3] = (uint8_t)lround(a * 255);
            }
        }
    }
    free(band);
    free(tile);
    return ok;
}

int native_tiff_read(const uint8_t *data, size_t n, Got *g) {
    File f = {data, n, 0, g->why};
    TIFFOpenOptions *o = TIFFOpenOptionsAlloc();
    TIFFOpenOptionsSetErrorHandlerExtR(o, tiff_says, g->why);
    TIFFOpenOptionsSetWarningHandlerExtR(o, tiff_warns, NULL);
    TIFF *t = TIFFClientOpenExt("picture", "r", &f, tiff_read, tiff_write, tiff_seek, tiff_close, tiff_size, tiff_map, tiff_unmap, o);
    TIFFOpenOptionsFree(o);
    if (!t) return *g->why ? 0 : no(g->why, "the file is damaged");
    int ok = 0;
    uint32_t w = 0, h = 0;
    uint16_t bits = 1, samples = 1, what = 0, extra = 0, form = SAMPLEFORMAT_UINT, *extras = NULL;
    TIFFGetField(t, TIFFTAG_IMAGEWIDTH, &w);
    TIFFGetField(t, TIFFTAG_IMAGELENGTH, &h);
    TIFFGetFieldDefaulted(t, TIFFTAG_BITSPERSAMPLE, &bits);
    TIFFGetFieldDefaulted(t, TIFFTAG_SAMPLESPERPIXEL, &samples);
    TIFFGetFieldDefaulted(t, TIFFTAG_SAMPLEFORMAT, &form);
    TIFFGetFieldDefaulted(t, TIFFTAG_EXTRASAMPLES, &extra, &extras);
    TIFFGetField(t, TIFFTAG_PHOTOMETRIC, &what);
    if (!room(g, w, h)) goto out;
    int colors = what == PHOTOMETRIC_RGB ? 3 : what == PHOTOMETRIC_MINISBLACK ? 1 : 0;
    int alpha = samples > colors && extra && extras[0] != EXTRASAMPLE_UNSPECIFIED;
    uint32_t icc_n = 0;
    void *icc = NULL;
    if (colors && samples >= colors && (form == SAMPLEFORMAT_IEEEFP ? bits == 16 || bits == 32 : form == SAMPLEFORMAT_UINT && bits == 32))
        ok = tiff_wide(t, g, colors, samples, bits, form, alpha, alpha && extras[0] == EXTRASAMPLE_ASSOCALPHA, TIFFGetField(t, TIFFTAG_ICCPROFILE, &icc_n, &icc) && icc_n);
    else if (colors && samples > colors && extra && extras[0] == EXTRASAMPLE_UNASSALPHA && (bits == 8 || bits == 16) && form == SAMPLEFORMAT_UINT && !TIFFIsTiled(t)) ok = tiff_rows(t, g, colors, samples, bits);
    else {
        TIFFRGBAImage img;
        char why[1024] = "";
        if (!TIFFRGBAImageOK(t, why) || !TIFFRGBAImageBegin(&img, t, 0, why)) {
            g->why[0] = 0;
            no(g->why, strstr(why, "32-bit") || strstr(why, "64-bit") ? "a TIFF with this many bits for each color can't be opened" : "%s", why);
            goto out;
        }
        /* As the rows lie in the file. How it is to be held, the camera's notes say. */
        img.orientation = img.req_orientation = ORIENTATION_TOPLEFT;
        ok = TIFFRGBAImageGet(&img, (uint32_t *)(void *)g->px, w, h);
        if (img.alpha) unweaken(g->px, (size_t)w * h);
        TIFFRGBAImageEnd(&img);
    }
    if (!ok && !*g->why) no(g->why, "the file is damaged");
out:
    if (ok) g->pages = TIFFNumberOfDirectories(t);
    TIFFClose(t);
    return ok;
}

/* ---- JPEG ---- */

typedef struct {
    struct jpeg_error_mgr own;
    jmp_buf back;
    char *why;
} Wrong;

static void jpeg_fails(j_common_ptr c) {
    Wrong *w = (Wrong *)c->err;
    char text[JMSG_LENGTH_MAX];
    w->own.format_message(c, text);
    no(w->why, "%s", text);
    longjmp(w->back, 1);
}

static void jpeg_is_quiet(j_common_ptr c) { (void)c; }

int native_jpeg_write(const Give *g, Part *out, char *why) {
    static const char exif[] = "Exif\0", xmp[] = "http://ns.adobe.com/xap/1.0/";
    struct jpeg_compress_struct c;
    Wrong wrong = {.why = why};
    unsigned char *volatile buf = NULL;
    unsigned char *mem = NULL;
    unsigned long n = 0;
    c.err = jpeg_std_error(&wrong.own);
    wrong.own.error_exit = jpeg_fails;
    wrong.own.output_message = jpeg_is_quiet;
    if (setjmp(wrong.back)) {
        /* What was written so far is left behind: the library may have moved it and freed `mem`. */
        jpeg_destroy_compress(&c);
        free(buf);
        return 0;
    }
    jpeg_create_compress(&c);
    jpeg_mem_dest(&c, &mem, &n);
    c.image_width = g->w;
    c.image_height = g->h;
    c.input_components = 4;
    c.in_color_space = JCS_EXT_RGBX;
    jpeg_set_defaults(&c);
    jpeg_set_quality(&c, g->quality, TRUE);
    c.optimize_coding = TRUE;
    c.comp_info[0].h_samp_factor = g->chroma == 444 ? 1 : 2;
    c.comp_info[0].v_samp_factor = g->chroma == 420 ? 2 : 1;
    c.density_unit = 1;
    double dpi = g->dpi < 1 ? 1 : g->dpi > 65535 ? 65535 : g->dpi;
    c.X_density = c.Y_density = (UINT16)(dpi + 0.5);
    jpeg_start_compress(&c, TRUE);
    /* One of these holds 64 KB and no more. */
    if (g->exif.n && g->exif.n <= 65533 - 6) {
        buf = malloc(g->exif.n + 6);
        if (buf) {
            memcpy(buf, exif, 6);
            memcpy(buf + 6, g->exif.at, g->exif.n);
            jpeg_write_marker(&c, JPEG_APP0 + 1, buf, (unsigned)g->exif.n + 6);
        }
        free(buf);
        buf = NULL;
    }
    if (g->xmp.n && g->xmp.n <= 65533 - sizeof xmp) {
        buf = malloc(g->xmp.n + sizeof xmp);
        if (buf) {
            memcpy(buf, xmp, sizeof xmp);
            memcpy(buf + sizeof xmp, g->xmp.at, g->xmp.n);
            jpeg_write_marker(&c, JPEG_APP0 + 1, buf, (unsigned)(g->xmp.n + sizeof xmp));
        }
        free(buf);
        buf = NULL;
    }
    if (g->icc.n) jpeg_write_icc_profile(&c, g->icc.at, (unsigned)g->icc.n);
    while (c.next_scanline < c.image_height) {
        JSAMPROW row = (JSAMPROW)(g->px + (size_t)c.next_scanline * g->w * 4);
        jpeg_write_scanlines(&c, &row, 1);
    }
    jpeg_finish_compress(&c);
    jpeg_destroy_compress(&c);
    out->at = mem;
    out->n = n;
    return 1;
}

/* ---- JPEG XR, by Microsoft's own library (jxrlib) ---- */

/* What a JPEG XR file takes besides the picture. */
typedef struct {
    /* 24 or 32 bits a pixel. */
    int32_t bits;
    /* The quantisers, 1 being lossless: brightness for the coarsest, middle and finest parts of the
     * picture, then colour for the same three; and how much the blocks overlap, 0 to 2. */
    uint8_t qp[6], overlap;
    /* The camera's notes and the place's, each a list of entries alone (numbers counted from its own
     * start); and the picture's own as entries one after the other: number, kind, length (2, 2 and 4
     * bytes) and the bytes. */
    Part camera, place, words;
} Jxr;

/* A stream into memory that grows, kept after the library has closed it. */
typedef struct {
    uint8_t *at;
    size_t n, cap, pos;
} Sink;

static ERR sink_close(struct WMPStream **me) {
    free(*me);
    *me = NULL;
    return WMP_errSuccess;
}

static Bool sink_end(struct WMPStream *me) {
    Sink *k = me->state.pvObj;
    return k->pos >= k->n;
}

static ERR sink_read(struct WMPStream *me, void *to, size_t n) {
    Sink *k = me->state.pvObj;
    if (k->pos > k->n || n > k->n - k->pos) return WMP_errFileIO;
    memcpy(to, k->at + k->pos, n);
    k->pos += n;
    return WMP_errSuccess;
}

static ERR sink_write(struct WMPStream *me, const void *from, size_t n) {
    Sink *k = me->state.pvObj;
    if (k->pos + n > k->cap) {
        size_t cap = (k->pos + n) * 2;
        uint8_t *a = realloc(k->at, cap);
        if (!a) return WMP_errOutOfMemory;
        memset(a + k->cap, 0, cap - k->cap);
        k->at = a;
        k->cap = cap;
    }
    memcpy(k->at + k->pos, from, n);
    k->pos += n;
    if (k->pos > k->n) k->n = k->pos;
    return WMP_errSuccess;
}

static ERR sink_seek(struct WMPStream *me, size_t at) {
    ((Sink *)me->state.pvObj)->pos = at;
    return WMP_errSuccess;
}

static ERR sink_where(struct WMPStream *me, size_t *at) {
    *at = ((Sink *)me->state.pvObj)->pos;
    return WMP_errSuccess;
}

/* One sample, 0 to 1 (or past it, for light). */
static double jxr_sample(const uint8_t *at, int depth) {
    switch (depth) {
    case BD_8:
        return at[0] / 255.0;
    case BD_16: {
        uint16_t v;
        memcpy(&v, at, 2);
        return v / 65535.0;
    }
    case BD_16S: {
        int16_t v;
        memcpy(&v, at, 2);
        return v / 8192.0;
    }
    case BD_16F: {
        uint16_t v;
        memcpy(&v, at, 2);
        return tiff_half(v);
    }
    case BD_32: {
        uint32_t v;
        memcpy(&v, at, 4);
        return v / 4294967295.0;
    }
    case BD_32S: {
        int32_t v;
        memcpy(&v, at, 4);
        return v / 16777216.0;
    }
    case BD_32F: {
        float v;
        memcpy(&v, at, 4);
        return isnan(v) ? 0 : v;
    }
    }
    return 0;
}

/* Every kind of pixel the library hands out but those of printing (CMYK), of many channels and of
 * YUV. Fixed point, half and full floats are light, as Windows takes them (scRGB), and become sRGB,
 * past what that holds clipped; the others are sRGB already. */
static int jxr_decode(const uint8_t *data, size_t n, Got *g) {
    PKCodecFactory *cf = NULL;
    PKImageDecode *d = NULL;
    struct WMPStream *ws = NULL;
    uint8_t *band = NULL;
    int ok = 0;
    if (PKCreateCodecFactory(&cf, WMP_SDK_VERSION) || cf->CreateCodec(&IID_PKImageWmpDecode, (void **)&d)) {
        no(g->why, "JPEG XR can't be read here");
        goto out;
    }
    /* Only read. */
    if (CreateWS_Memory(&ws, (void *)data, n) || d->Initialize(d, ws)) {
        no(g->why, "the file is damaged");
        goto out;
    }
    PKPixelFormatGUID form;
    I32 w = 0, h = 0;
    d->GetPixelFormat(d, &form);
    d->GetSize(d, &w, &h);
    PKPixelInfo pi = {0};
    pi.pGUIDPixFmt = &form;
    if (PixelFormatLookup(&pi, LOOKUP_FORWARD)) {
        no(g->why, "the file is of a kind of JPEG XR thrivePaint doesn't know");
        goto out;
    }
    int cfm = pi.cfColorFormat, depth = pi.bdBitDepth, alpha = !!(pi.grBit & PK_pixfmtHasAlpha), weak = !!(pi.grBit & PK_pixfmtPreMul), bgr = !!(pi.grBit & PK_pixfmtBGR);
    if (cfm == CMYK) {
        no(g->why, "a JPEG XR in printing colors (CMYK) can't be opened");
        goto out;
    }
    if (cfm != Y_ONLY && cfm != CF_RGB && cfm != CF_RGBE) {
        no(g->why, "a JPEG XR of this kind (%s) can't be opened", cfm == NCOMPONENT ? "many channels" : "YUV");
        goto out;
    }
    /* Light in numbers, which can be brighter than white: handed over as it is, to be brought down as
     * Paint.NET does. Except one shared exponent's (RGBE), which it clips at white and shows in Display P3. */
    int linear = depth == BD_16S || depth == BD_16F || depth == BD_32S || depth == BD_32F, rgbe = cfm == CF_RGBE;
    g->deep = linear ? 2 : 0;
    if (rgbe) g->primaries = 12, g->transfer = 13;
    if (w <= 0 || h <= 0 || !room(g, (uint64_t)w, (uint64_t)h)) {
        if (!*g->why) no(g->why, "the file is damaged");
        goto out;
    }
    size_t unit = pi.cbitUnit, stride = (((size_t)w * unit + 7) / 8 + 15) & ~(size_t)15;
    if ((uint64_t)stride * (uint64_t)h > g->most * 4) {
        no(g->why, "it is %d by %d pixels, and there isn't enough memory for that", w, h);
        goto out;
    }
    /* With room to spare below, should the library write a block's rows whole. */
    band = malloc(stride * ((size_t)h + 16));
    if (!band) {
        no(g->why, "there is not enough memory for %d by %d pixels", w, h);
        goto out;
    }
    memset(band, 0, stride * ((size_t)h + 16));
    /* What covers how much as a picture of its own is decoded only when asked for. */
    if (d->WMP.bHasAlpha) d->WMP.wmiSCP.uAlphaMode = 2;
    PKRect all = {0, 0, w, h};
    if (d->Copy(d, &all, band, (U32)stride)) {
        no(g->why, "the file is damaged");
        goto out;
    }
    int colors = cfm == Y_ONLY ? 1 : 3;
    size_t step = depth == BD_8 ? 1 : depth == BD_16 || depth == BD_16S || depth == BD_16F ? 2 : 4;
    for (I32 y = 0; y < h; y++) {
        const uint8_t *row = band + (size_t)y * stride;
        uint8_t *to = g->px + (size_t)y * (size_t)w * 4;
        float *light = (float *)g->px + (size_t)y * (size_t)w * 4;
        for (I32 x = 0; x < w; x++, to += 4, light += 4) {
            const uint8_t *at = row + (size_t)x * unit / 8;
            double v[4] = {0, 0, 0, 1};
            if (depth == BD_1 || depth == BD_1alt) {
                int bit = (row[x >> 3] >> (7 - (x & 7))) & 1;
                v[0] = v[1] = v[2] = bit == (pi.uInterpretation != PK_PI_W0);
            } else if (depth == BD_565 || depth == BD_5 || depth == BD_10) {
                uint32_t p = 0;
                memcpy(&p, at, depth == BD_10 ? 4 : 2);
                int gb = depth == BD_565 ? 6 : depth == BD_5 ? 5 : 10, rb = depth == BD_10 ? 10 : 5;
                v[2] = (p & ((1u << rb) - 1)) / (double)((1u << rb) - 1);
                v[1] = ((p >> rb) & ((1u << gb) - 1)) / (double)((1u << gb) - 1);
                v[0] = ((p >> (rb + gb)) & ((1u << rb) - 1)) / (double)((1u << rb) - 1);
            } else if (cfm == CF_RGBE) {
                double e = at[3] ? ldexp(1.0, at[3] - (128 + 8)) : 0;
                for (int c = 0; c < 3; c++) v[c] = at[c] * e;
            } else {
                for (int c = 0; c < colors; c++) v[c] = jxr_sample(at + (size_t)c * step, depth);
                if (colors == 1) v[1] = v[2] = v[0];
                else if (bgr) {
                    double b = v[0];
                    v[0] = v[2];
                    v[2] = b;
                }
                if (alpha) v[3] = jxr_sample(at + (size_t)colors * step, depth);
            }
            double a = v[3] < 0 ? 0 : v[3] > 1 ? 1 : v[3];
            if (weak && a > 0 && a < 1)
                for (int c = 0; c < 3; c++) v[c] /= a;
            if (linear) {
                for (int c = 0; c < 3; c++) light[c] = (float)v[c];
                light[3] = (float)a;
                continue;
            }
            if (rgbe) {
                for (int c = 0; c < 3; c++) v[c] = v[c] < 0 ? 0 : v[c] > 1 ? 1 : v[c];
                for (int c = 0; c < 3; c++) to[c] = tiff_encode(into_p3[c][0] * v[0] + into_p3[c][1] * v[1] + into_p3[c][2] * v[2]);
                to[3] = 255;
                continue;
            }
            for (int c = 0; c < 3; c++) to[c] = (uint8_t)lround((v[c] < 0 ? 0 : v[c] > 1 ? 1 : v[c]) * 255);
            to[3] = (uint8_t)lround(a * 255);
        }
    }
    U32 frames = 1;
    if (!d->GetFrameCount(d, &frames) && frames > 1) g->pages = frames;
    ok = 1;
out:
    free(band);
    if (d) d->Release(&d);
    if (ws) CloseWS_Memory(&ws);
    if (cf) cf->Release(&cf);
    if (!ok) {
        free(g->px);
        g->px = NULL;
    }
    return ok;
}

/* What one copy of the program tells the other. */
typedef struct {
    int32_t ok;
    uint32_t w, h, pages, deep;
    uint8_t primaries, transfer;
    char why[200];
} JxrSaid;

static int jxr_put(int fd, const void *from, size_t n) {
    for (const uint8_t *at = from; n;) {
        ssize_t k = write(fd, at, n);
        if (k < 0 && errno == EINTR) continue;
        if (k <= 0) return 0;
        at += k, n -= (size_t)k;
    }
    return 1;
}

/* Waits a minute at most for anything at all to come. */
static int jxr_get(int fd, void *to, size_t n) {
    for (uint8_t *at = to; n;) {
        struct pollfd p = {fd, POLLIN, 0};
        int r = poll(&p, 1, 60000);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return 0;
        ssize_t k = read(fd, at, n);
        if (k < 0 && errno == EINTR) continue;
        if (k <= 0) return 0;
        at += k, n -= (size_t)k;
    }
    return 1;
}

/* The library stops the program where a file is damaged in ways it didn't foresee (Debian's is
 * built with its assertions), and a damaged file can make it read or write where it shouldn't. So it
 * reads in a copy of the program, which hands over what it made: a file can end that copy, never the
 * program and the pictures open in it. */
int native_jxr_read(const uint8_t *data, size_t n, Got *g) {
    int fd[2];
    if (pipe2(fd, O_CLOEXEC)) return no(g->why, "JPEG XR can't be read here");
    pid_t child = fork();
    if (child < 0) {
        close(fd[0]), close(fd[1]);
        return no(g->why, "JPEG XR can't be read here");
    }
    if (child == 0) {
        close(fd[0]);
        /* Should a file end it, that is no crash of the program's: nothing is written down of it. */
        struct rlimit none = {0, 0};
        setrlimit(RLIMIT_CORE, &none);
        prctl(PR_SET_DUMPABLE, 0, 0, 0, 0);
        Got mine = *g;
        mine.px = NULL;
        mine.why[0] = 0;
        JxrSaid said = {0};
        said.ok = jxr_decode(data, n, &mine);
        said.w = mine.w, said.h = mine.h, said.pages = mine.pages, said.deep = mine.deep;
        said.primaries = mine.primaries, said.transfer = mine.transfer;
        memcpy(said.why, mine.why, sizeof said.why);
        if (jxr_put(fd[1], &said, sizeof said) && said.ok) jxr_put(fd[1], mine.px, (size_t)mine.w * mine.h * (mine.deep == 2 ? 16 : 4));
        _exit(0);
    }
    close(fd[1]);
    JxrSaid said;
    int ok = 0;
    if (!jxr_get(fd[0], &said, sizeof said)) no(g->why, "the file is damaged");
    else if (!said.ok) {
        said.why[sizeof said.why - 1] = 0;
        memcpy(g->why, said.why, sizeof said.why);
        if (!*g->why) no(g->why, "the file is damaged");
    } else if ((g->deep = said.deep == 2 ? 2 : 0, room(g, said.w, said.h))) {
        ok = jxr_get(fd[0], g->px, (size_t)said.w * said.h * (g->deep == 2 ? 16 : 4));
        if (ok) g->pages = said.pages ? said.pages : 1, g->primaries = said.primaries, g->transfer = said.transfer;
        else no(g->why, "the file is damaged");
    }
    close(fd[0]);
    /* One that is stuck is stopped. */
    if (!ok) kill(child, SIGKILL);
    while (waitpid(child, NULL, 0) < 0 && errno == EINTR) {
    }
    return ok;
}

/* The picture's own notes that the library has a place for, from `words`. */
static void jxr_words(const Part *p, DESCRIPTIVEMETADATA *m) {
    for (size_t i = 0; p->at && i + 8 <= p->n;) {
        uint16_t id, kind;
        uint32_t len;
        memcpy(&id, p->at + i, 2);
        memcpy(&kind, p->at + i + 2, 2);
        memcpy(&len, p->at + i + 4, 4);
        i += 8;
        if (len > p->n - i) break;
        const uint8_t *v = p->at + i;
        i += len;
        DPKPROPVARIANT *to = id == 270 ? &m->pvarImageDescription : id == 271 ? &m->pvarCameraMake : id == 272 ? &m->pvarCameraModel : id == 305 ? &m->pvarSoftware : id == 306 ? &m->pvarDateTime : id == 315 ? &m->pvarArtist : id == 33432 ? &m->pvarCopyright : id == 269 ? &m->pvarDocumentName : id == 285 ? &m->pvarPageName : id == 316 ? &m->pvarHostComputer : id == 18246 ? &m->pvarRatingStars : id == 18249 ? &m->pvarRatingValue : NULL;
        if (!to || to->vt != DPKVT_EMPTY) continue;
        if (kind == 2 && id != 18246 && id != 18249) {
            char *s = malloc(len + 1);
            if (!s) continue;
            memcpy(s, v, len);
            s[len] = 0;
            to->vt = DPKVT_LPSTR;
            to->VT.pszVal = s;
        } else if (kind == 3 && len >= 2 && (id == 18246 || id == 18249)) {
            to->vt = DPKVT_UI2;
            memcpy(&to->VT.uiVal, v, 2);
        }
    }
}

/* Pixels as they are into a file of the library's own kind. Everything but the pixels may be left out. */
static int jxr_encode(const PKPixelFormatGUID *form, uint32_t w, uint32_t h, uint8_t *px, size_t stride, const uint8_t qp[6], int overlap, double dpi, const Give *g, const Jxr *j, Part *out, char *why) {
    PKCodecFactory *cf = NULL;
    PKImageEncode *e = NULL;
    Sink k = {0};
    DESCRIPTIVEMETADATA words;
    memset(&words, 0, sizeof words);
    int ok = 0;
    struct WMPStream *ws = calloc(1, sizeof *ws);
    PKPixelInfo pi = {0};
    pi.pGUIDPixFmt = form;
    if (!ws || PixelFormatLookup(&pi, LOOKUP_FORWARD)) {
        no(why, "there is not enough memory for it");
        goto out;
    }
    ws->state.pvObj = &k;
    ws->fMem = 1;
    ws->Close = sink_close;
    ws->EOS = sink_end;
    ws->Read = sink_read;
    ws->Write = sink_write;
    ws->SetPos = sink_seek;
    ws->GetPos = sink_where;
    if (PKCreateCodecFactory(&cf, WMP_SDK_VERSION) || cf->CreateCodec(&IID_PKImageWmpEncode, (void **)&e)) {
        no(why, "JPEG XR can't be written here");
        goto out;
    }
    CWMIStrCodecParam p;
    memset(&p, 0, sizeof p);
    p.cfColorFormat = pi.cfColorFormat == Y_ONLY || pi.cfColorFormat == CMYK ? pi.cfColorFormat : YUV_444;
    p.bdBitDepth = BD_LONG;
    p.bfBitstreamFormat = FREQUENCY;
    p.bProgressiveMode = 1;
    /* Two levels of overlap want the picture two blocks (32 pixels) wide at least. */
    p.olOverlap = overlap >= 2 && w >= 32 ? OL_TWO : overlap >= 1 ? OL_ONE : OL_NONE;
    p.sbSubband = SB_ALL;
    p.uAlphaMode = pi.grBit & PK_pixfmtHasAlpha ? 2 : 0;
    p.uiDefaultQPIndex = qp[0];
    p.uiDefaultQPIndexYLP = qp[1];
    p.uiDefaultQPIndexYHP = qp[2];
    p.uiDefaultQPIndexU = p.uiDefaultQPIndexV = qp[3];
    p.uiDefaultQPIndexULP = p.uiDefaultQPIndexVLP = qp[4];
    p.uiDefaultQPIndexUHP = p.uiDefaultQPIndexVHP = qp[5];
    /* From here the encoder has the stream, and closes it. */
    struct WMPStream *given = ws;
    ws = NULL;
    if (e->Initialize(e, given, &p, sizeof p)) {
        no(why, "JPEG XR can't be written here");
        goto out;
    }
    /* What covers how much is never made rougher. */
    e->WMP.wmiSCP_Alpha.uiDefaultQPIndex = e->WMP.wmiSCP_Alpha.uiDefaultQPIndexYLP = e->WMP.wmiSCP_Alpha.uiDefaultQPIndexYHP = 1;
    if (j) jxr_words(&j->words, &words);
    float r = dpi > 0 ? (float)dpi : 96;
    if (e->SetPixelFormat(e, *form) || e->SetSize(e, (I32)w, (I32)h) || e->SetResolution(e, r, r) || (g && g->icc.n && e->SetColorContext(e, g->icc.at, (U32)g->icc.n)) ||
        (g && g->xmp.n && PKImageEncode_SetXMPMetadata_WMP(e, g->xmp.at, (U32)g->xmp.n)) || (j && j->camera.n && PKImageEncode_SetEXIFMetadata_WMP(e, j->camera.at, (U32)j->camera.n)) ||
        (j && j->place.n && PKImageEncode_SetGPSInfoMetadata_WMP(e, j->place.at, (U32)j->place.n)) || e->SetDescriptiveMetadata(e, &words)) {
        no(why, "the picture's notes can't be written into a JPEG XR file");
        goto out;
    }
    if (g && g->stop && *g->stop) goto out;
    if (e->WritePixels(e, h, px, (U32)stride)) {
        no(why, "JPEG XR couldn't write this picture");
        goto out;
    }
    ok = 1;
out:
    if (e && e->Release(&e) && ok) ok = no(why, "JPEG XR couldn't write this picture");
    free(ws);
    if (cf) cf->Release(&cf);
    FreeDescMetadata(&words.pvarImageDescription), FreeDescMetadata(&words.pvarCameraMake), FreeDescMetadata(&words.pvarCameraModel), FreeDescMetadata(&words.pvarSoftware);
    FreeDescMetadata(&words.pvarDateTime), FreeDescMetadata(&words.pvarArtist), FreeDescMetadata(&words.pvarCopyright), FreeDescMetadata(&words.pvarDocumentName);
    FreeDescMetadata(&words.pvarPageName), FreeDescMetadata(&words.pvarHostComputer);
    if (ok && k.n >= 8) {
        /* The library writes where the alpha picture ends for how long it is: put right. */
        uint32_t at, from = 0, put = 0;
        memcpy(&at, k.at + 4, 4);
        uint16_t entries = 0;
        if (at <= k.n - 2) memcpy(&entries, k.at + at, 2);
        for (uint32_t i = 0; i < entries && (size_t)at + 2 + 12 * (i + 1) <= k.n; i++) {
            uint8_t *en = k.at + at + 2 + 12 * i;
            uint16_t tag;
            memcpy(&tag, en, 2);
            if (tag == 0xbcc2) memcpy(&from, en + 8, 4);
            if (tag == 0xbcc3) put = (uint32_t)(en + 8 - k.at);
        }
        if (from && put && from < k.n) {
            uint32_t len = (uint32_t)(k.n - from);
            memcpy(k.at + put, &len, 4);
        }
    }
    if (ok) {
        out->at = k.at;
        out->n = k.n;
    } else
        free(k.at);
    return ok;
}

/* As Paint.NET writes it: 24 bits a pixel, or 32 with what covers how much as a picture of its own
 * (planar alpha), kept losslessly; the colors at full resolution (4:4:4), in frequency order. */
int native_jxr_write(const Give *g, const Jxr *j, Part *out, char *why) {
    int four = j->bits == 32;
    size_t n = (size_t)g->w * g->h, stride = (size_t)g->w * (four ? 4 : 3);
    uint8_t *px = malloc(stride * g->h);
    if (!px) return no(why, "there is not enough memory for it");
    for (size_t i = 0; i < n; i++) {
        const uint8_t *f = g->px + 4 * i;
        uint8_t *t = px + i * (four ? 4 : 3);
        t[0] = f[2], t[1] = f[1], t[2] = f[0];
        if (four) t[3] = f[3];
    }
    int ok = jxr_encode(four ? &GUID_PKPixelFormat32bppBGRA : &GUID_PKPixelFormat24bppBGR, g->w, g->h, px, stride, j->qp, j->overlap, g->dpi, g, j, out, why);
    free(px);
    return ok;
}

/* For the tests: the other kinds of pixel there are, written losslessly as they are given. */
int native_jxr_write_as(int form, uint32_t w, uint32_t h, uint8_t *px, size_t stride, Part *out, char *why) {
    static const PKPixelFormatGUID *const forms[] = {&GUID_PKPixelFormat24bppRGB, &GUID_PKPixelFormat32bppPBGRA, &GUID_PKPixelFormat48bppRGB, &GUID_PKPixelFormat64bppRGBAHalf,
                                                     &GUID_PKPixelFormat8bppGray, &GUID_PKPixelFormatBlackWhite, &GUID_PKPixelFormat16bppRGB565, &GUID_PKPixelFormat128bppRGBAFloat,
                                                     &GUID_PKPixelFormat32bppRGBE, &GUID_PKPixelFormat64bppRGBFixedPoint, &GUID_PKPixelFormat32bppCMYK};
    static const uint8_t lossless[6] = {1, 1, 1, 1, 1, 1};
    if (form < 0 || form >= (int)(sizeof forms / sizeof *forms)) return no(why, "no such kind");
    return jxr_encode(forms[form], w, h, px, stride, lossless, 0, 96, NULL, NULL, out, why);
}
