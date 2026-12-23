// STEP, IGES and VRML, read with Open CASCADE. In the first two surfaces are exact, so they are
// cut into triangles here, as fine as a picture needs.
#include <cmath>
#include "out.h"
#include <BRepBndLib.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <Bnd_Box.hxx>
#include <IGESCAFControl_Reader.hxx>
#include <RWMesh_FaceIterator.hxx>
#include <STEPCAFControl_Reader.hxx>
#include <Standard_Failure.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <VrmlAPI_CafReader.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <XCAFPrs_DocumentExplorer.hxx>
#include <map>

template <class Reader> static bool transfer(const char *path, const Handle(TDocStd_Document) & doc) {
    Reader r;
    r.SetColorMode(true);
    r.SetNameMode(false);
    r.SetLayerMode(false);
    return r.ReadFile(path) == IFSelect_RetDone && r.Transfer(doc);
}

static void load(const char *path, Out &out) {
    std::string end = path;
    end = end.substr(end.find_last_of('.') + 1);
    for (char &c : end) c = char(tolower(c));
    Handle(TDocStd_Document) doc = new TDocStd_Document("BinXCAF");
    XCAFDoc_DocumentTool::ShapeTool(doc->Main());
    bool ok, mesh = end == "wrl";
    if (mesh) {
        VrmlAPI_CafReader r;
        r.SetDocument(doc);
        ok = r.Perform(path, Message_ProgressRange());
    } else if (end == "igs" || end == "iges") {
        ok = transfer<IGESCAFControl_Reader>(path, doc);
    } else {
        ok = transfer<STEPCAFControl_Reader>(path, doc);
    }
    if (!ok) wrong("the file is damaged, or it isn't what its name says");

    std::map<uint32_t, uint32_t> looks;
    float none[3] = {0, 0, 0};
    uint32_t plain = out.add_look(false, none);
    auto look = [&](const Quantity_ColorRGBA &c) {
        const Quantity_Color &q = c.GetRGB();
        float rgb[3] = {to_screen(float(q.Red())), to_screen(float(q.Green())), to_screen(float(q.Blue()))};
        uint32_t key = Out::byte(rgb[0]) | Out::byte(rgb[1]) << 8 | Out::byte(rgb[2]) << 16;
        auto known = looks.find(key);
        return known != looks.end() ? known->second : looks[key] = out.add_look(true, rgb);
    };
    // How fine goes by the size of all of it, so that a screw in a large machine doesn't cost
    // what it would alone.
    Bnd_Box box;
    TDF_LabelSequence roots;
    XCAFDoc_DocumentTool::ShapeTool(doc->Main())->GetFreeShapes(roots);
    for (int i = 1; i <= roots.Length(); i++) {
        BRepBndLib::Add(XCAFDoc_ShapeTool::GetShape(roots.Value(i)), box, true);
    }
    double wide = box.IsVoid() ? 1 : sqrt(box.SquareExtent());
    for (int i = 1; i <= roots.Length() && !mesh; i++) {
        BRepMesh_IncrementalMesh(XCAFDoc_ShapeTool::GetShape(roots.Value(i)), std::max(wide * 0.0003, 1e-6), false, 0.25, true);
    }
    std::vector<float> points, normals;
    std::vector<uint32_t> faces;
    uint32_t last = plain;
    auto flush = [&] {
        out.part(last, points, normals, {}, {}, faces);
        points.clear(), normals.clear(), faces.clear();
    };
    for (XCAFPrs_DocumentExplorer at(doc, XCAFPrs_DocumentExplorerFlags_OnlyLeafNodes); at.More(); at.Next()) {
        const XCAFPrs_DocumentNode &node = at.Current();
        for (RWMesh_FaceIterator f(node.RefLabel, node.Location, true, node.Style); f.More(); f.Next()) {
            if (f.IsEmptyMesh()) continue;
            uint32_t now = f.HasFaceColor() ? look(f.FaceColor()) : plain;
            // All of one part either say which way they face or don't.
            bool dirs = f.HasNormals();
            if (now != last || (!points.empty() && dirs != !normals.empty())) flush();
            last = now;
            uint32_t first = uint32_t(points.size() / 3);
            for (int k = f.NodeLower(); k <= f.NodeUpper(); k++) {
                gp_Pnt p = f.NodeTransformed(k);
                points.insert(points.end(), {float(p.X()), float(p.Y()), float(p.Z())});
                if (dirs) {
                    gp_Dir d = f.NormalTransformed(k);
                    normals.insert(normals.end(), {float(d.X()), float(d.Y()), float(d.Z())});
                }
            }
            for (int k = f.ElemLower(); k <= f.ElemUpper(); k++) {
                Poly_Triangle t = f.TriangleOriented(k);
                for (int j = 1; j <= 3; j++) faces.push_back(first + uint32_t(t.Value(j) - f.NodeLower()));
            }
        }
    }
    flush();
}

int main(int argc, char **argv) {
    return run(argc, argv, [](const char *path, Out &out) {
        try {
            load(path, out);
        } catch (const Standard_OutOfMemory &) {
            wrong("it needs more memory than there is");
        } catch (const Standard_Failure &) {
            wrong("the file is damaged, or it can't be read");
        }
    });
}
