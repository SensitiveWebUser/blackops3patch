// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{CharacterIndex, Directive, ModelString};
use crate::protections::activity::{self, Activity, Verdict};
use crate::protections::{Evidence, Telemetry, input_class, registry, sanitized};

crate::protections::class_names! {
    pub fn directive_class => ["directive-over-length", "directive-broken-binding"];
    pub fn model_string_class => ["model-string-unterminated", "model-string-broken-escape"];
    pub fn model_path_class => ["model-path-key-over-length"];
    pub fn allocate_node_class => [
        "model-node-null-path",
        "model-node-pool-exhausted",
        "model-node-path-over-length",
    ];
    pub fn system_info_class => ["system-info-no-buffer", "system-info-truncated"];
}

pub fn report_directive(d: Directive, changed: bool, t: &impl Telemetry) {
    let v = match (d, changed) {
        (Directive::Reject, _) => Verdict::Acted(0),
        (Directive::Forward { .. }, true) => Verdict::Acted(1),
        (Directive::Forward { .. }, false) => Verdict::Passed,
    };
    activity::STEAM_007.count(v, t);
}

pub fn report_model_string(m: ModelString, broken: bool, t: &impl Telemetry) {
    let v = match (m, broken) {
        (ModelString::Replaced { .. }, _) => Verdict::Acted(0),
        (ModelString::Forward { .. }, true) => Verdict::Acted(1),
        (ModelString::Forward { .. }, false) => Verdict::Passed,
    };
    activity::STEAM_008.count(v, t);
}

input_class! {
    pub enum WrappedTextClass {
        Console => "console-text-broken-escape",
        CountedLines => "counted-text-broken-escape",
    }
}

pub fn report_wrapped_text(class: WrappedTextClass, cleaned: bool, t: &impl Telemetry) {
    let altered = cleaned.then_some(Evidence::of(class));
    let _ = sanitized(&registry::STEAM_041, altered, t);
}

pub fn report_model_path(allowed: bool, t: &impl Telemetry) {
    activity::STEAM_009.count(activity::verdict(allowed, 0), t);
}

pub fn report_allocate_node(v: Verdict, t: &impl Telemetry) {
    activity::STEAM_010.count(v, t);
}

pub fn report_character_index(c: CharacterIndex, t: &impl Telemetry) {
    activity::STEAM_011.count(activity::verdict(c == CharacterIndex::CallOriginal, 0), t);
}

pub fn report_qmemcpy(rejected: bool, t: &impl Telemetry) {
    activity::STEAM_012.count(activity::verdict(!rejected, 0), t);
}

pub fn report_subscribe_ugc(allowed: bool, t: &impl Telemetry) {
    activity::STEAM_013.each("workshop subscribe", activity::verdict(allowed, 0), t);
}

pub fn report_refused(a: &Activity, what: &str, t: &impl Telemetry) {
    a.each(what, Verdict::Acted(0), t);
}

pub fn report_system_info(out_len: usize, t: &impl Telemetry) {
    let fits = out_len > contracts::version::VERSION_FULL.len();
    let v = match out_len {
        0 => Verdict::Acted(0),
        _ if !fits => Verdict::Acted(1),
        _ => Verdict::Passed,
    };
    activity::STEAM_016.count(v, t);
}
