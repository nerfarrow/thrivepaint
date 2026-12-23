// What these programs share: how they write, and that they end with thrivePaint.
//
// The form: "TPM1", then pictures, looks and parts, each after how many there are; core's
// model/beside.rs reads it. If a file can't be read, the last line on stderr is "wrong: why".
#pragma once
#include <cstdint>
#include <cstdio>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <csignal>
#include <exception>
#include <new>
#include <string>
#include <vector>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <unistd.h>

struct Out {
    std::vector<char> head, parts;
    uint32_t pictures = 0, looks = 0, n = 0;
    std::vector<char> picture, look;

    static void add(std::vector<char> &v, const void *p, size_t n) {
        const char *c = static_cast<const char *>(p);
        v.insert(v.end(), c, c + n);
    }
    static void u32(std::vector<char> &v, uint32_t x) { add(v, &x, 4); }
    static void floats(std::vector<char> &v, const std::vector<float> &f) { add(v, f.data(), f.size() * 4); }

    /// how: 0 a name, 1 a whole file, 2 pixels.
    uint32_t add_picture(uint32_t how, uint32_t w, uint32_t h, const void *p, size_t n) {
        u32(picture, how), u32(picture, w), u32(picture, h), u32(picture, uint32_t(n));
        add(picture, p, n);
        return pictures++;
    }
    /// Colors are from 0 to 1, as they are shown on a screen.
    uint32_t add_look(bool has, const float c[3], uint32_t of = UINT32_MAX) {
        uint8_t b[4] = {byte(c[0]), byte(c[1]), byte(c[2]), 255};
        u32(look, has), add(look, b, 4), u32(look, of);
        return looks++;
    }
    /// normals, uv and colors (4 bytes a point) are as long as the points, or empty.
    void part(uint32_t of, const std::vector<float> &points, const std::vector<float> &normals, const std::vector<float> &uv, const std::vector<uint8_t> &colors, const std::vector<uint32_t> &faces) {
        size_t many = points.size() / 3;
        uint32_t flags = (normals.size() == many * 3 ? 1 : 0) | (uv.size() == many * 2 ? 2 : 0) | (colors.size() == many * 4 ? 4 : 0);
        if (!many || faces.empty()) return;
        u32(parts, of), u32(parts, flags), u32(parts, uint32_t(many)), u32(parts, uint32_t(faces.size() / 3));
        floats(parts, points);
        if (flags & 1) floats(parts, normals);
        if (flags & 2) floats(parts, uv);
        if (flags & 4) add(parts, colors.data(), colors.size());
        add(parts, faces.data(), faces.size() * 4);
        n++;
    }
    void write(FILE *to) {
        add(head, "TPM1", 4);
        u32(head, pictures), add(head, picture.data(), picture.size());
        u32(head, looks), add(head, look.data(), look.size());
        u32(head, n);
        fwrite(head.data(), 1, head.size(), to);
        fwrite(parts.data(), 1, parts.size(), to);
        fflush(to);
    }
    static uint8_t byte(float v) { return v <= 0 ? 0 : v >= 1 ? 255 : uint8_t(v * 255 + 0.5f); }
};

[[noreturn]] inline void wrong(const std::string &why) {
    fprintf(stderr, "\nwrong: %s\n", why.c_str());
    fflush(stderr);
    _exit(1);
}

inline float to_screen(float v) {
    return v <= 0.0031308f ? 12.92f * v : 1.055f * powf(v, 1 / 2.4f) - 0.055f;
}

/// It ends with thrivePaint, gets half of the memory at most, and what the libraries print goes to
/// stderr, not between the numbers. Returns where those go.
inline int begin() {
    prctl(PR_SET_PDEATHSIG, SIGKILL);
    // A damaged file that asks for more than there is gets an answer instead of the whole machine.
    rlim_t half = rlim_t(sysconf(_SC_PHYS_PAGES)) * rlim_t(sysconf(_SC_PAGESIZE)) / 2;
    rlimit room = {half, half}, none = {0, 0};
    setrlimit(RLIMIT_DATA, &room);
    setrlimit(RLIMIT_CORE, &none);
    int to = dup(1);
    dup2(2, 1);
    return to;
}

/// `read` fills it.
template <class F> int run(int argc, char **argv, F read) {
    if (argc != 2) {
        fprintf(stderr, "%s FILE: writes the model in it to stdout, for thrivePaint\n", argv[0]);
        return 2;
    }
    int to = begin();
    try {
        Out out;
        read(argv[1], out);
        if (!out.n) wrong("there are no surfaces in it");
        FILE *f = fdopen(to, "wb");
        if (f) out.write(f);
        _exit(f && !ferror(f) ? 0 : 1);
    } catch (const std::bad_alloc &) {
        wrong("it needs more memory than there is");
    } catch (const std::exception &e) {
        wrong(e.what());
    }
}
