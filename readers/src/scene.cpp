// glTF, FBX, Collada, 3D Studio and Blender, read with Assimp.
#include <cmath>
#include "out.h"
#include <assimp/GltfMaterial.h>
#include <assimp/Importer.hpp>
#include <assimp/config.h>
#include <assimp/postprocess.h>
#include <assimp/scene.h>
#include <map>

static void load(const char *path, Out &out) {
    Assimp::Importer in;
    // Only surfaces: no lines, no loose points.
    in.SetPropertyInteger(AI_CONFIG_PP_SBP_REMOVE, aiPrimitiveType_POINT | aiPrimitiveType_LINE);
    const aiScene *s = in.ReadFile(path, aiProcess_Triangulate | aiProcess_SortByPType | aiProcess_PreTransformVertices | aiProcess_GenUVCoords | aiProcess_TransformUVCoords);
    if (!s) {
        std::string why = in.GetErrorString();
        wrong(why.find("bad_alloc") != why.npos ? "the file is damaged, or it needs more memory than there is" : why);
    }
    std::string end = path;
    end = end.substr(end.find_last_of('.') + 1);
    for (char &c : end) c = char(tolower(c));
    // These give colors as light adds up, the others as a screen shows them.
    bool straight = end == "glb" || end == "gltf" || end == "blend";
    auto shown = [&](float v) { return straight ? to_screen(v) : v; };

    std::map<std::string, uint32_t> pictures;
    for (unsigned i = 0; i < s->mNumMaterials; i++) {
        const aiMaterial *m = s->mMaterials[i];
        uint32_t picture = UINT32_MAX;
        aiString name;
        if (m->GetTexture(aiTextureType_BASE_COLOR, 0, &name) == AI_SUCCESS || m->GetTexture(aiTextureType_DIFFUSE, 0, &name) == AI_SUCCESS || m->GetTexture(aiTextureType_EMISSIVE, 0, &name) == AI_SUCCESS) {
            auto known = pictures.find(name.C_Str());
            if (known != pictures.end()) {
                picture = known->second;
            } else {
                const aiTexture *t = s->GetEmbeddedTexture(name.C_Str());
                if (!t) {
                    picture = out.add_picture(0, 0, 0, name.C_Str(), name.length);
                } else if (!t->mHeight) {
                    picture = out.add_picture(1, 0, 0, t->pcData, t->mWidth);
                } else {
                    std::vector<uint8_t> px(size_t(t->mWidth) * t->mHeight * 4);
                    for (size_t k = 0; k < px.size() / 4; k++) {
                        const aiTexel &p = t->pcData[k];
                        px[4 * k] = p.r, px[4 * k + 1] = p.g, px[4 * k + 2] = p.b, px[4 * k + 3] = p.a;
                    }
                    picture = out.add_picture(2, t->mWidth, t->mHeight, px.data(), px.size());
                }
                pictures[name.C_Str()] = picture;
            }
        }
        aiColor4D c(1, 1, 1, 1);
        bool has = m->Get(AI_MATKEY_BASE_COLOR, c) == AI_SUCCESS || m->Get(AI_MATKEY_COLOR_DIFFUSE, c) == AI_SUCCESS;
        aiString called;
        // Assimp's own, where the file has none.
        if (m->Get(AI_MATKEY_NAME, called) == AI_SUCCESS && !strcmp(called.C_Str(), AI_DEFAULT_MATERIAL_NAME)) has = false;
        // In the older kinds a picture stands instead of the color, whatever that says.
        if (picture != UINT32_MAX && !(has && straight)) has = true, c = aiColor4D(1, 1, 1, 1);
        float rgb[3] = {shown(c.r), shown(c.g), shown(c.b)};
        out.add_look(has, rgb, picture);
    }
    const float white[3] = {1, 1, 1};
    uint32_t tinted = out.add_look(true, white);
    for (unsigned i = 0; i < s->mNumMeshes; i++) {
        const aiMesh *m = s->mMeshes[i];
        std::vector<float> points, normals, uv;
        std::vector<uint8_t> colors;
        std::vector<uint32_t> faces;
        for (unsigned k = 0; k < m->mNumVertices; k++) {
            const aiVector3D &p = m->mVertices[k];
            points.insert(points.end(), {p.x, p.y, p.z});
            // Assimp makes every Blender model round; where its edges are is found out better from its shape.
            if (m->HasNormals() && end != "blend") normals.insert(normals.end(), {m->mNormals[k].x, m->mNormals[k].y, m->mNormals[k].z});
            if (m->HasTextureCoords(0)) uv.insert(uv.end(), {m->mTextureCoords[0][k].x, m->mTextureCoords[0][k].y});
            if (m->HasVertexColors(0)) {
                const aiColor4D &c = m->mColors[0][k];
                colors.insert(colors.end(), {Out::byte(shown(c.r)), Out::byte(shown(c.g)), Out::byte(shown(c.b)), 255});
            }
        }
        // A list of colors that nobody filled in.
        size_t dark = 0;
        for (size_t k = 0; k < colors.size(); k += 4) dark += !(colors[k] | colors[k + 1] | colors[k + 2]);
        if (dark * 4 == colors.size()) colors.clear();
        for (unsigned k = 0; k < m->mNumFaces; k++) {
            const aiFace &f = m->mFaces[k];
            if (f.mNumIndices == 3) faces.insert(faces.end(), f.mIndices, f.mIndices + 3);
        }
        // Colors at the points count for more than a material that says nothing.
        aiString called;
        bool plain = m->mMaterialIndex >= s->mNumMaterials || (s->mMaterials[m->mMaterialIndex]->Get(AI_MATKEY_NAME, called) == AI_SUCCESS && !strcmp(called.C_Str(), AI_DEFAULT_MATERIAL_NAME));
        out.part(plain && !colors.empty() ? tinted : m->mMaterialIndex, points, normals, uv, colors, faces);
    }
}

int main(int argc, char **argv) {
    return run(argc, argv, load);
}
