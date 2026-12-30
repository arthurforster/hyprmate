#include "manager.hpp"

#include <cairo/cairo.h>
#include <cmath>
#include <hyprland/src/render/Context.hpp>
#include <hyprland/src/render/pass/TexPassElement.hpp>
#include <pango/pangocairo.h>

using namespace Hyprmate;

struct SCanvas {
    cairo_surface_t* surface;
    cairo_t*         cr;

    SCanvas(double w, double h, double scale) {
        surface = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, std::max(1, static_cast<int>(std::ceil(w * scale))), std::max(1, static_cast<int>(std::ceil(h * scale))));
        cr      = cairo_create(surface);
        cairo_scale(cr, scale, scale);
        cairo_set_line_join(cr, CAIRO_LINE_JOIN_ROUND);
        cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
    }
    ~SCanvas() {
        cairo_destroy(cr);
        cairo_surface_destroy(surface);
    }
    SP<Render::ITexture> texture() {
        cairo_surface_flush(surface);
        return g_pHyprRenderer->createTexture(surface);
    }
    void color(const CHyprColor& c, double a = 1) {
        cairo_set_source_rgba(cr, c.r, c.g, c.b, a);
    }
    void rounded(double x, double y, double w, double h, double r) {
        r = std::min({r, w / 2, h / 2});
        cairo_new_sub_path(cr);
        cairo_arc(cr, x + w - r, y + r, r, -M_PI / 2, 0);
        cairo_arc(cr, x + w - r, y + h - r, r, 0, M_PI / 2);
        cairo_arc(cr, x + r, y + h - r, r, M_PI / 2, M_PI);
        cairo_arc(cr, x + r, y + r, r, M_PI, 3 * M_PI / 2);
        cairo_close_path(cr);
    }
};

// Text pill; measures only when there is no canvas yet.
static Vector2D pill(cairo_t* cr, const std::string& text, double size, double maxWidth, SCanvas* draw, Vector2D at, const CHyprColor& bg) {
    auto* layout = pango_cairo_create_layout(cr);
    auto* font   = pango_font_description_from_string("Sans Semi-Bold");
    pango_font_description_set_absolute_size(font, size * PANGO_SCALE);
    pango_layout_set_font_description(layout, font);
    pango_layout_set_text(layout, text.c_str(), -1);
    int w = 0, h = 0;
    pango_layout_get_pixel_size(layout, &w, &h);
    if (w > maxWidth) {
        pango_layout_set_width(layout, static_cast<int>(maxWidth * PANGO_SCALE));
        pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
        pango_layout_get_pixel_size(layout, &w, &h);
    }
    const Vector2D SIZE{w + size * 1.2, h + size * 0.5};
    if (draw) {
        draw->rounded(at.x, at.y, SIZE.x, SIZE.y, size * 0.75);
        draw->color(bg, 0.95);
        cairo_fill(draw->cr);
        const double LUMA = 0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b;
        cairo_set_source_rgba(draw->cr, LUMA > 0.6 ? 0.08 : 1, LUMA > 0.6 ? 0.08 : 1, LUMA > 0.6 ? 0.08 : 1, 1);
        cairo_move_to(draw->cr, at.x + size * 0.6, at.y + size * 0.25);
        pango_cairo_show_layout(draw->cr, layout);
    }
    pango_font_description_free(font);
    g_object_unref(layout);
    return SIZE;
}

static Vector2D measure(const std::string& text, double size, double maxWidth) {
    SCanvas c(1, 1, 1);
    return pill(c.cr, text, size, maxWidth, nullptr, {}, {});
}

static void draw(SP<Render::ITexture> tex, const CBox& global, PHLMONITOR mon, Render::CRenderContext& ctx, float alpha) {
    if (!tex)
        return;
    CTexPassElement::SRenderData data;
    data.tex = tex;
    data.box = global.copy().translate(-mon->m_position).scale(mon->m_scale).round();
    data.a   = alpha;
    Render::IHyprRenderer::addPassElement(ctx, makeUnique<CTexPassElement>(std::move(data)));
}

// The tip of the arrow is at (PAD, PAD) of the cursor picture.
constexpr double PAD = 6;

static void      buildCursor(CAgent& a, float scale, int key) {
    const int    SIZE  = key / 2; // the key is made in renderAgent
    const double S     = SIZE;
    const bool   LABEL = key & 1;
    const auto   PILL  = LABEL ? measure(a.m_name, 12, 220) : Vector2D{};
    const double W = PAD * 2 + std::max(S, S * 0.62 + PILL.x), H = PAD * 2 + S + (LABEL ? PILL.y : 0);

    SCanvas      c(W, H, scale);
    cairo_translate(c.cr, PAD, PAD);
    const auto ARROW = [&](double dx, double dy) {
        const double K = S / 24;
        cairo_new_path(c.cr);
        cairo_move_to(c.cr, dx, dy);
        cairo_line_to(c.cr, dx + 5.2 * K, dy + 20.5 * K);
        cairo_line_to(c.cr, dx + 9.6 * K, dy + 12.4 * K);
        cairo_line_to(c.cr, dx + 18.6 * K, dy + 10.4 * K);
        cairo_close_path(c.cr);
    };
    ARROW(0.8, 1.6);
    cairo_set_source_rgba(c.cr, 0, 0, 0, 0.35);
    cairo_set_line_width(c.cr, 5);
    cairo_stroke(c.cr);
    ARROW(0, 0);
    cairo_set_source_rgba(c.cr, 1, 1, 1, 1);
    cairo_set_line_width(c.cr, 4);
    cairo_stroke_preserve(c.cr);
    c.color(a.m_color);
    cairo_set_line_width(c.cr, 1);
    cairo_stroke_preserve(c.cr);
    cairo_fill(c.cr);
    if (LABEL)
        pill(c.cr, a.m_name, 12, 220, &c, {S * 0.62, S * 0.86}, a.m_color);

    a.m_cursorTex      = c.texture();
    a.m_cursorTexScale = scale;
    a.m_cursorTexKey   = key;
    a.m_cursorTexSize  = {W, H};
}

static std::map<std::pair<uint32_t, int>, SP<Render::ITexture>> rings;

static SP<Render::ITexture>                                     ringTexture(CAgent& a, float scale) {
    if (rings.size() > 32)
        rings.clear();
    auto& tex = rings[{a.m_color.getAsHex(), static_cast<int>(scale * 100)}];
    if (!tex) {
        SCanvas c(80, 80, scale);
        cairo_arc(c.cr, 40, 40, 34, 0, 2 * M_PI);
        c.color(a.m_color, 0.25);
        cairo_fill_preserve(c.cr);
        c.color(a.m_color, 1);
        cairo_set_line_width(c.cr, 4);
        cairo_stroke(c.cr);
        tex = c.texture();
    }
    return tex;
}

void Hyprmate::clearTextures() {
    rings.clear();
}

void Hyprmate::renderAgent(CAgent& a, PHLMONITOR mon, Render::CRenderContext& ctx) {
    const int KEY = static_cast<int>(config.cursorSize->value()) * 2 + (config.showLabel->value() ? 1 : 0);
    if (!a.m_cursorTex || a.m_cursorTexScale != mon->m_scale || a.m_cursorTexKey != KEY)
        buildCursor(a, mon->m_scale, KEY);

    if (const auto AGE = since(a.m_clickAt); AGE < 320) {
        const double T = AGE / 320.0, R = 8 + 24 * (1 - std::pow(1 - T, 3));
        draw(ringTexture(a, mon->m_scale), CBox{a.m_pos.x - R, a.m_pos.y - R, 2 * R, 2 * R}, mon, ctx, 1 - T);
    }
    const float ALPHA = manager->m_stopped ? 0.4F : 1.F;
    draw(a.m_cursorTex, CBox{a.m_pos - Vector2D{PAD, PAD}, a.m_cursorTexSize}, mon, ctx, ALPHA);
}

void Hyprmate::damageMark(const SMark& m) {
    if (const auto MON = m.ws ? m.ws->m_monitor.lock() : nullptr)
        g_pHyprRenderer->damageBox(m.texBox.copy().translate(MON->m_position));
}

void Hyprmate::renderMark(SMark& m, PHLMONITOR mon, Render::CRenderContext& ctx) {
    if (!m.ws || !m.ws->visible() || m.ws->m_monitor != mon)
        return;
    if (!m.tex || m.texScale != mon->m_scale) {
        const auto   PILL = m.text.empty() ? Vector2D{} : measure(m.text, 15, 360);
        const double M    = m.shape == "arrow" ? 90 : 14; // room around the box
        const double H    = m.box.h + 2 * M + (m.text.empty() ? 0 : PILL.y + 6);
        // keep the note on the monitor: above the box if there is no space below, and moved sideways
        const bool   ABOVE = !m.text.empty() && m.box.y + m.box.h + M + PILL.y + 6 > mon->m_size.y;
        const double TOP   = ABOVE ? PILL.y + 6 : 0;
        const double NOTE  = std::clamp(m.box.x - M + 2, 0.0, std::max(0.0, mon->m_size.x - PILL.x));
        const double LEFT = std::min(m.box.x - M, NOTE), W = std::max(m.box.x + m.box.w + M, NOTE + PILL.x + 2) - LEFT;

        SCanvas      c(W, H, mon->m_scale);
        const auto   SHAPE = [&] {
            const double X = m.box.x - LEFT, Y = TOP + M;
            if (m.shape == "circle") {
                cairo_save(c.cr);
                cairo_translate(c.cr, X + m.box.w / 2, Y + m.box.h / 2);
                cairo_scale(c.cr, m.box.w / 2 + 6, m.box.h / 2 + 6);
                cairo_new_path(c.cr);
                cairo_arc(c.cr, 0, 0, 1, 0, 2 * M_PI);
                cairo_restore(c.cr);
            } else if (m.shape == "arrow") {
                const double TX = X + m.box.w / 2, TY = Y + m.box.h / 2;
                cairo_new_path(c.cr);
                cairo_move_to(c.cr, TX - 70, TY - 70);
                cairo_line_to(c.cr, TX, TY);
                cairo_move_to(c.cr, TX - 24, TY - 4);
                cairo_line_to(c.cr, TX, TY);
                cairo_line_to(c.cr, TX - 4, TY - 24);
            } else
                c.rounded(X - 4, Y - 4, m.box.w + 8, m.box.h + 8, 10);
        };
        SHAPE();
        cairo_set_source_rgba(c.cr, 1, 1, 1, 0.9);
        cairo_set_line_width(c.cr, 7);
        cairo_stroke(c.cr);
        SHAPE();
        c.color(m.color);
        cairo_set_line_width(c.cr, 4);
        cairo_stroke(c.cr);
        if (!m.text.empty())
            pill(c.cr, m.text, 15, 360, &c, Vector2D(NOTE - LEFT, ABOVE ? 0.0 : m.box.h + 2 * M + 2), m.color);

        m.tex      = c.texture();
        m.texScale = mon->m_scale;
        m.texBox   = CBox{LEFT, m.box.y - M - TOP, W, H};
    }
    const auto TIME = std::chrono::duration_cast<Ms>(m.until - Clock::now()).count();
    draw(m.tex, m.texBox.copy().translate(mon->m_position), mon, ctx, std::clamp(TIME / 250.F, 0.F, 1.F));
}
