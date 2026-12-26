//! EternalMonitor4CSP fork: the settings of the iPad's fingers
//! (`input::fingers`), on the Settings page. Fork text is Japanese only and
//! stays out of the translation catalog.

use std::time::Instant;

use eframe::egui::{
    self, pos2, vec2, Color32, CursorIcon, Rect, Response, Sense, Stroke, Ui, WidgetInfo,
};

use super::theme::*;
use super::widgets::{self, GAP};
use super::AnalyzerApp;
use crate::input::fingers::{self, FingerMode, FingerSettings, TapAction};
use crate::input::pencil_actions::{self, Key, PencilAction, PencilSettings};

impl AnalyzerApp {
    pub(super) fn fingers_section(&mut self, ui: &mut Ui) {
        let before = fingers::current();
        let mut s = before;
        widgets::group(ui, "指とペン（EternalMonitor4CSP）", |ui| {
            widgets::setting_row(
                ui,
                "指の扱い",
                "iPad の「ペンで描画」がオンのときの指。キャンバス：指は移動・拡大縮小・回転だけに使い、手のひらほど大きい接触は無視する。ホバー：大きさでは判定しない。ペンのみ：指を使わない。どのモードでも、ペンが近いあいだに置いた指は離すまで無視する。",
                300.0,
                |ui| {
                    widgets::segmented(
                        ui,
                        "finger_mode",
                        &mut s.mode,
                        &[
                            (FingerMode::Canvas, "キャンバス"),
                            (FingerMode::Hover, "ホバー"),
                            (FingerMode::PenOnly, "ペンのみ"),
                        ],
                    );
                },
            );
            widgets::divider(ui);
            let canvas = s.mode == FingerMode::Canvas;
            slider_row(
                ui,
                "手のひらとみなす大きさ",
                "キャンバスモードで、接触の半径（iPad のポイント）がこれより大きいものを手のひらとして無視する。",
                canvas,
                &mut s.palm_radius_pt,
                10.0..=150.0,
                1.0,
                "pt",
            );
            widgets::divider(ui);
            widgets::setting_row(
                ui,
                "1本指も送る",
                "オフ：指は2本そろってから PC に届く。オン：1本でも届き、何をするかはクリスタの設定（シングルスワイプ、修飾キー設定のロングプレス）で決まる。",
                64.0,
                |ui| {
                    widgets::toggle(ui, &mut s.single_finger, "1本指も送る");
                },
            );
            widgets::divider(ui);
            tap_row(
                ui,
                "2本指でタップ",
                "two_tap",
                &mut s.two_finger_tap,
                TapAction::Undo,
                "取り消し",
            );
            widgets::divider(ui);
            tap_row(
                ui,
                "3本指でタップ",
                "three_tap",
                &mut s.three_finger_tap,
                TapAction::Redo,
                "やり直し",
            );
            widgets::divider(ui);
            ms_row(
                ui,
                "指を送る時間差",
                "2本の指を少しずらして PC に送る。同時に送るとクリスタのキャンバスが一瞬崩れる。",
                &mut s.stagger_ms,
                0.0..=200.0,
            );
            widgets::divider(ui);
            ms_row(
                ui,
                "判定を待つ時間",
                "指が届いてから、クリスタがジェスチャーを判定し終えるまで指を動かさずに待つ。",
                &mut s.ease_wait_ms,
                0.0..=400.0,
            );
            widgets::divider(ui);
            ms_row(
                ui,
                "追いつく時間",
                "待ったあと、実際の指の位置まで少しずつ近づける時間。短いと一度に飛ぶ。",
                &mut s.ease_ramp_ms,
                0.0..=400.0,
            );
            widgets::divider(ui);
            ms_row(
                ui,
                "タップとみなす時間",
                "これより短く、ほとんど動かさずに離した指はタップ。",
                &mut s.tap_ms,
                100.0..=500.0,
            );
            widgets::divider(ui);
            let mut slop = s.tap_slop_px as f32;
            slider_row(
                ui,
                "タップとみなす動き",
                "これより大きく動いた指はタップではなく、ジェスチャーとして PC に送る（PC の画面のピクセル）。",
                true,
                &mut slop,
                8.0..=64.0,
                2.0,
                "px",
            );
            s.tap_slop_px = slop.round() as u32;
            widgets::divider(ui);
            widgets::setting_row(
                ui,
                "ペンのあとマウスを元の位置に戻す",
                "ペンが iPad に近づいたときのカーソルの位置を覚え、ペンのあとで手元のマウスを最初に動かしたとき、カーソルをその位置へ戻す。戻すのは最初の1回だけで、そのあとはマウスで iPad の画面も操作できる。",
                64.0,
                |ui| {
                    widgets::toggle(
                        ui,
                        &mut s.return_cursor_after_pen,
                        "ペンのあとマウスを元の位置に戻す",
                    );
                },
            );
            widgets::divider(ui);
            widgets::setting_row(
                ui,
                "初期値に戻す",
                "この節の設定をすべて初期値に戻す。",
                120.0,
                |ui| {
                    if ui.button("初期値に戻す").clicked() {
                        s = FingerSettings::default();
                    }
                },
            );
        });
        ui.add_space(GAP - 6.0);
        if s != before {
            fingers::set_current(s);
            // Sliders change every frame while dragged: saved once they rest.
            self.settings_dirty_at = Some(Instant::now());
        }
        self.pencil_section(ui);
    }

    fn pencil_section(&mut self, ui: &mut Ui) {
        let before = pencil_actions::current();
        let mut s = before.clone();
        widgets::group(ui, "Apple Pencil（EternalMonitor4CSP）", |ui| {
            action_row(
                ui,
                "ダブルタップ",
                "Apple Pencil Pro / 第2世代をダブルタップしたとき。ツールの切り替え（消しゴム・スポイト・手のひら）は、次に同じ操作をするまでキーを押したままにし、離すと元のツールに戻る。",
                "double_tap",
                &mut s.double_tap,
                &mut s.double_tap_key,
            );
            widgets::divider(ui);
            action_row(
                ui,
                "スクイーズ",
                "Apple Pencil Pro を握ったとき（握り終わりで1回）。",
                "squeeze",
                &mut s.squeeze,
                &mut s.squeeze_key,
            );
            widgets::divider(ui);
            key_row(
                ui,
                "クイックアクセスのキー",
                "「クイックアクセス」で押すキー。クリスタの［ファイル］→［ショートカットキー設定］→ 設定領域「ポップアップパレット」→「クイックアクセス」に同じキーを割り当てておく。",
                "quick_access_key",
                &mut s.quick_access_key,
            );
            widgets::divider(ui);
            widgets::setting_row(
                ui,
                "初期値に戻す",
                "この節の設定をすべて初期値に戻す。",
                120.0,
                |ui| {
                    if ui.button("初期値に戻す").clicked() {
                        s = PencilSettings::default();
                    }
                },
            );
        });
        ui.add_space(GAP - 6.0);
        if s != before {
            pencil_actions::set_current(s);
            self.settings_dirty_at = Some(Instant::now());
        }
    }
}

const PENCIL_ACTIONS: &[(PencilAction, &str)] = &[
    (PencilAction::Eraser, "消しゴムとの切り替え（E）"),
    (PencilAction::Eyedropper, "スポイトとの切り替え（I）"),
    (PencilAction::Hand, "手のひらとの切り替え（Space）"),
    (PencilAction::Undo, "取り消し（Ctrl+Z）"),
    (PencilAction::Redo, "やり直し（Ctrl+Y）"),
    (PencilAction::Deselect, "選択範囲の解除（Ctrl+D）"),
    (PencilAction::QuickAccess, "クイックアクセス"),
    (PencilAction::HidePalettes, "パレットを隠す（Tab）"),
    (PencilAction::Key, "任意のキー"),
    (PencilAction::None, "なし"),
];

fn action_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    id: &str,
    value: &mut PencilAction,
    key: &mut String,
) {
    let label = |action: PencilAction| {
        PENCIL_ACTIONS
            .iter()
            .find(|(a, _)| *a == action)
            .map_or("", |(_, label)| label)
    };
    widgets::setting_row(ui, title, description, 300.0, |ui| {
        ui.vertical(|ui| {
            let combo = widgets::combo(ui.id().with(id), label(*value), 260.0).show_ui(ui, |ui| {
                ui.set_min_width(260.0);
                for &(action, text) in PENCIL_ACTIONS {
                    ui.selectable_value(value, action, text);
                }
            });
            widgets::name_combo(ui, &combo.response, label(*value));
            if *value == PencilAction::Key {
                key_field(ui, id, key);
            }
        });
    });
}

fn key_row(ui: &mut Ui, title: &str, description: &str, id: &str, key: &mut String) {
    widgets::setting_row(ui, title, description, 300.0, |ui| key_field(ui, id, key));
}

/// Horizontal slider snapping to `step`. Left and right arrows adjust it
/// when focused. Upstream's, which 0.4 dropped from `widgets`.
fn slider(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    width: f32,
    label: &str,
) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
    let (lo, hi) = (*range.start(), *range.end());
    let rail = Rect::from_center_size(rect.center(), vec2(width - 18.0, 4.0));
    let snap = |v: f32| ((v / step).round() * step).clamp(lo, hi);

    if let Some(pointer) = response.interact_pointer_pos() {
        if response.is_pointer_button_down_on() || response.clicked() {
            let t = ((pointer.x - rail.left()) / rail.width()).clamp(0.0, 1.0);
            let next = snap(lo + t * (hi - lo));
            if next != *value {
                *value = next;
                response.mark_changed();
            }
        }
    }
    if response.has_focus() {
        // Left and right adjust the value instead of moving focus.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
        let delta = ui.input(|i| {
            let mut d = 0.0;
            if i.key_pressed(egui::Key::ArrowRight) {
                d += step;
            }
            if i.key_pressed(egui::Key::ArrowLeft) {
                d -= step;
            }
            d
        });
        if delta != 0.0 {
            let next = snap(*value + delta);
            if next != *value {
                *value = next;
                response.mark_changed();
            }
        }
    }
    let current = *value;
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::slider(enabled, f64::from(current), label));

    if ui.is_rect_visible(rect) {
        let t = ((current - lo) / (hi - lo)).clamp(0.0, 1.0);
        let knob_x = rail.left() + t * rail.width();
        let painter = ui.painter();
        painter.rect_filled(rail, 2.0, SURFACE_HOVER);
        painter.rect_filled(
            Rect::from_min_max(rail.min, pos2(knob_x, rail.max.y)),
            2.0,
            ACCENT,
        );
        let active = response.hovered() || response.dragged();
        // The knob grows a little while it is being handled.
        let radius = 7.5
            + ui.ctx()
                .animate_bool_with_time(response.id.with("knob"), active, 0.1);
        let center = pos2(knob_x, rail.center().y);
        painter.circle_filled(
            center + vec2(0.0, 1.0),
            radius + 1.0,
            Color32::from_black_alpha(90),
        );
        painter.circle_filled(center, radius, TEXT);
        if response.has_focus() {
            painter.circle_stroke(
                center,
                radius + 3.0,
                Stroke::new(1.5, mix(CANVAS, ACCENT, 70)),
            );
        }
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A key combination as text, e.g. Ctrl+Shift+Q, flagged when it doesn't read.
fn key_field(ui: &mut Ui, id: &str, key: &mut String) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(key)
                .id_salt(id)
                .hint_text("Ctrl+Shift+Q")
                .desired_width(160.0),
        );
        if Key::parse(key).is_none() {
            ui.label(
                egui::RichText::new("読めないキー（例：Ctrl+Shift+Q、F5、Alt+1）")
                    .size(12.0)
                    .color(WARNING),
            );
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn slider_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    enabled: bool,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    unit: &str,
) {
    widgets::setting_row(ui, title, description, 290.0, |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            ui.add_sized(
                vec2(64.0, 24.0),
                egui::Label::new(mono(format!("{value:.0} {unit}"), 13.0)),
            );
            slider(ui, value, range, step, 210.0, title);
        });
    });
}

fn ms_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<f32>,
) {
    let mut ms = *value as f32;
    slider_row(ui, title, description, true, &mut ms, range, 10.0, "ms");
    *value = ms.round() as u32;
}

fn tap_row(
    ui: &mut Ui,
    title: &str,
    id: &str,
    value: &mut TapAction,
    action: TapAction,
    label: &str,
) {
    widgets::setting_row(
        ui,
        title,
        "PC に送るキー操作（Ctrl+Z / Ctrl+Y）。",
        230.0,
        |ui| {
            widgets::segmented(ui, id, value, &[(action, label), (TapAction::None, "なし")]);
        },
    );
}
