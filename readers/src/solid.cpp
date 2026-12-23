// Puts solids together, cuts them apart and lays out flat figures in triangles, with Manifold.
// It reads what to do from stdin and writes what came of it to stdout, both in numbers with the low
// byte first; core's model/shape/ask.rs is the other end. If it can't be done, the last line on stderr
// is "wrong: why".
#include "out.h"
#include <manifold/manifold.h>
#include <manifold/polygon.h>
#include <stdexcept>

using namespace manifold;

namespace {

struct In {
    std::vector<char> all;
    size_t at = 0;

    void read() {
        char b[1 << 16];
        for (size_t n; (n = fread(b, 1, sizeof b, stdin)) > 0;) all.insert(all.end(), b, b + n);
    }
    template <class T> void take(T *to, size_t n) {
        if (n > (all.size() - at) / sizeof(T)) throw std::runtime_error("it ends too early");
        memcpy(to, all.data() + at, n * sizeof(T));
        at += n * sizeof(T);
    }
    template <class T> T one() {
        T v;
        take(&v, 1);
        return v;
    }
    template <class T> std::vector<T> list(size_t n) {
        if (n > (all.size() - at) / sizeof(T)) throw std::runtime_error("it ends too early");
        std::vector<T> v(n);
        take(v.data(), n);
        return v;
    }
};

// Each triangle keeps its number, so that whoever asked knows what each new one is a piece of.
Manifold solid(In &in, uint32_t id) {
    uint32_t points = in.one<uint32_t>(), faces = in.one<uint32_t>();
    MeshGL64 m;
    m.vertProperties = in.list<double>(size_t(points) * 3);
    auto t = in.list<uint32_t>(size_t(faces) * 3);
    m.triVerts.assign(t.begin(), t.end());
    m.runIndex = {0, m.triVerts.size()};
    m.runOriginalID = {id};
    m.faceID.resize(faces);
    for (size_t i = 0; i < faces; i++) m.faceID[i] = i;
    return Manifold(m);
}

void check(const Manifold &m, const char *what) {
    if (m.Status() != Manifold::Error::NoError) throw std::runtime_error(std::string("the ") + what + " isn't a closed solid (" + ErrorName(m.Status()) + ")");
}

struct Answer {
    std::vector<char> v;

    template <class T> void add(const T *p, size_t n) { Out::add(v, p, n * sizeof(T)); }
    void u32(uint32_t x) { add(&x, 1); }
    void put(const Manifold &m, uint32_t first) {
        check(m, "result");
        MeshGL64 g = m.GetMeshGL64();
        size_t faces = g.NumTri();
        u32(uint32_t(g.NumVert())), u32(uint32_t(faces));
        if (g.numProp == 3) add(g.vertProperties.data(), g.vertProperties.size());
        else for (size_t i = 0; i < g.NumVert(); i++) add(&g.vertProperties[i * g.numProp], 3);
        for (auto i : g.triVerts) u32(uint32_t(i));
        // Which of the solids it is from, and which of its triangles.
        size_t run = 0;
        for (size_t i = 0; i < faces; i++) {
            while (run + 1 < g.runOriginalID.size() && g.runIndex[run + 1] <= i * 3) run++;
            u32(g.runOriginalID.empty() ? UINT32_MAX : g.runOriginalID[run] - first);
            u32(g.faceID.empty() ? UINT32_MAX : uint32_t(g.faceID[i]));
        }
    }
};

void work(In &in, Answer &out) {
    char mark[4];
    in.take(mark, 4);
    if (memcmp(mark, "TPS1", 4)) throw std::runtime_error("that isn't from thrivePaint");
    uint32_t what = in.one<uint32_t>();
    if (what == 3) {
        // Rings, outer ones against the clock and holes with it: the points keep their numbers.
        PolygonsIdx p;
        int n = 0;
        for (uint32_t k = in.one<uint32_t>(); k > 0; k--) {
            auto xy = in.list<double>(size_t(in.one<uint32_t>()) * 2);
            SimplePolygonIdx ring;
            for (size_t i = 0; i < xy.size(); i += 2) ring.push_back({{xy[i], xy[i + 1]}, n++});
            p.push_back(ring);
        }
        auto t = TriangulateIdx(p);
        out.u32(uint32_t(t.size()));
        for (auto &f : t)
            for (int i = 0; i < 3; i++) out.u32(uint32_t(f[i]));
        return;
    }
    double number[4];
    in.take(number, 4);
    uint32_t many = in.one<uint32_t>(), others = in.one<uint32_t>();
    if (!many || many > 1000000 || others > 1000000) throw std::runtime_error("there is nothing to do");
    uint32_t first = Manifold::ReserveIDs(many + others);
    std::vector<Manifold> a, b;
    for (uint32_t i = 0; i < many; i++) a.push_back(solid(in, first + i)), check(a.back(), "model");
    for (uint32_t i = 0; i < others; i++) b.push_back(solid(in, first + many + i)), check(b.back(), "shape");
    if (what == 4) {
        // All of them become one, without what is inside.
        return out.put(Manifold::BatchBoolean(a, OpType::Add), first);
    }
    if (what == 5) {
        for (auto &m : a) out.put(m.AsOriginal().Simplify(number[0]), first);
        return;
    }
    if (what == 2) {
        for (auto &m : a) {
            auto two = m.SplitByPlane({number[0], number[1], number[2]}, number[3]);
            out.put(two.first, first), out.put(two.second, first);
        }
        return;
    }
    if (what != 1) throw std::runtime_error("that isn't something it can do");
    Manifold with = Manifold::BatchBoolean(b, OpType::Add);
    OpType how = number[0] == 0 ? OpType::Add : number[0] == 1 ? OpType::Subtract : OpType::Intersect;
    for (auto &m : a) out.put(m.Boolean(with, how), first);
}

}  // namespace

int main(int argc, char **) {
    if (argc != 1) {
        fprintf(stderr, "Puts solids together and cuts them, for thrivePaint: from stdin to stdout\n");
        return 2;
    }
    int to = begin();
    try {
        In in;
        in.read();
        Answer out;
        work(in, out);
        FILE *f = fdopen(to, "wb");
        if (f) fwrite(out.v.data(), 1, out.v.size(), f), fflush(f);
        _exit(f && !ferror(f) ? 0 : 1);
    } catch (const std::bad_alloc &) {
        wrong("it needs more memory than there is");
    } catch (const std::exception &e) {
        wrong(e.what());
    }
}
