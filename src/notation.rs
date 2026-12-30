//! 计算器谱转换核心：起音切分 → 调性检测 → 智能移调 → 1~4 声部编配 →
//! 节拍量化 → 计算器键谱 / 简谱 / 音名谱生成 → 计算器音色试听合成。

use crate::audio::{encode_wav, Audio, TARGET_SR};
use crate::dsp::Analysis;

pub const SHARP_NAMES: [&str; 12] = [
    "C", "升C", "D", "升D", "E", "F", "升F", "G", "升G", "A", "升A", "B",
];
pub const SYMBOL_NAMES: [&str; 12] = [
    "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
];
pub const SOLFEGE: [&str; 12] = [
    "Do", "升Do", "Re", "升Re", "Mi", "Fa", "升Fa", "Sol", "升Sol", "La", "升La", "Si",
];
pub const SHARP_SIGNS: [usize; 7] = [0, 7, 2, 9, 4, 11, 6]; // C G D A E B F#
pub const FLAT_SIGNS: [usize; 7] = [0, 5, 10, 3, 8, 1, 6]; // C F Bb Eb Ab Db Gb

/// 13 个计算器按键的固定音高：1..9 按 Do Re Mi Fa Sol La Si Do Re，
/// 运算符按计算器右列自上而下 ÷ × - + 接续，构成连续大调音阶。
pub struct KeyDef {
    pub label: &'static str,
    pub midi: i32,
    pub jianpu: &'static str,
}

pub const KEY_TABLE: [KeyDef; 13] = [
    KeyDef { label: "1", midi: 60, jianpu: "1" },
    KeyDef { label: "2", midi: 62, jianpu: "2" },
    KeyDef { label: "3", midi: 64, jianpu: "3" },
    KeyDef { label: "4", midi: 65, jianpu: "4" },
    KeyDef { label: "5", midi: 67, jianpu: "5" },
    KeyDef { label: "6", midi: 69, jianpu: "6" },
    KeyDef { label: "7", midi: 71, jianpu: "7" },
    KeyDef { label: "8", midi: 72, jianpu: "1'" },
    KeyDef { label: "9", midi: 74, jianpu: "2'" },
    KeyDef { label: "÷", midi: 76, jianpu: "3'" },
    KeyDef { label: "×", midi: 77, jianpu: "4'" },
    KeyDef { label: "-", midi: 79, jianpu: "5'" },
    KeyDef { label: "+", midi: 81, jianpu: "6'" },
];

const KEY_MIDI_SET: [i32; 13] = [
    60, 62, 64, 65, 67, 69, 71, 72, 74, 76, 77, 79, 81,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransposeMode {
    Auto,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grid {
    Loose,    // 每拍 2 格（八分音符）
    Standard, // 每拍 4 格（十六分音符）
    Fine,     // 每拍 8 格（三十二分音符）
}

impl Grid {
    pub fn subdiv(self) -> usize {
        match self {
            Grid::Loose => 2,
            Grid::Standard => 4,
            Grid::Fine => 8,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub parts: usize,
    pub transpose: TransposeMode,
    pub grid: Grid,
    pub sensitivity: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            parts: 1,
            transpose: TransposeMode::Auto,
            grid: Grid::Standard,
            sensitivity: 1.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NoteEvent {
    pub midi: i32, // 已映射到计算器音域的 MIDI；-1 为休止
    pub steps: usize,
}

#[derive(Clone, Debug)]
pub struct PartScore {
    pub index: usize,
    pub title: String,
    pub events: Vec<NoteEvent>,
    pub key_line: String,
    pub jianpu_line: String,
    pub note_line: String,
    pub note_count: usize,
    pub wav: Vec<u8>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct AccidentalRow {
    pub cn: &'static str,        // "升C"
    pub jianpu: &'static str,    // "#1"
    pub key: &'static str,       // 建议计算器键
    pub close: &'static str,     // 近似发音键
    pub count: usize,            // 本谱中出现次数
}

#[derive(Clone, Debug)]
pub struct Score {
    pub bpm: f32,
    pub duration: f32,
    pub source_key: String,
    pub source_accidentals: String,
    pub transpose_semitones: i32,
    pub natural_ratio: f32,
    pub chromatic_count: usize,
    pub parts: Vec<PartScore>,
    pub all_wav: Vec<u8>,
    pub accidentals: Vec<AccidentalRow>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct RawEvent {
    time: f32,
    pitches: Vec<(i32, f32)>, // (midi 四舍五入, 强度)
}

pub fn convert(audio: &Audio, analysis: &Analysis, opts: &Options) -> Score {
    let parts = opts.parts.clamp(1, 4);
    let subdiv = opts.grid.subdiv();
    let beat_sec = 60.0 / analysis.bpm.max(40.0);
    let step_sec = beat_sec / subdiv as f32;

    let raw = extract_events(analysis, opts.sensitivity, parts);
    let warnings = if raw.is_empty() {
        vec!["未能从音频中识别出稳定音高，请尝试提高灵敏度或换一段旋律清晰的音频".into()]
    } else {
        Vec::new()
    };

    let (tonic, minor, accidental_desc) = detect_key(&raw);
    let source_key = format!("{}{}", SHARP_NAMES[tonic], if minor { "小调" } else { "大调" });
    let shift = match opts.transpose {
        TransposeMode::Keep => 0,
        TransposeMode::Auto => best_transpose(&raw),
    };

    // 统计自动移调后的自然音覆盖率与半音残留
    let mut natural = 0usize;
    let mut total = 0usize;
    for ev in &raw {
        for &(m, _) in &ev.pitches {
            total += 1;
            let folded = fold_to_keys(m + shift);
            if KEY_MIDI_SET.contains(&folded) {
                natural += 1;
            }
        }
    }
    let natural_ratio = if total == 0 { 1.0 } else { natural as f32 / total as f32 };

    // 按节拍量化每个 onset 的步号
    let mut quant: Vec<(usize, Vec<(i32, f32)>)> = Vec::new();
    let mut last_step = 0usize;
    for (i, ev) in raw.iter().enumerate() {
        let rel = (ev.time - analysis.beat_phase) / step_sec;
        let mut step = rel.round().max(0.0) as usize;
        if let Some(&(prev, _)) = quant.last() {
            if step <= prev {
                step = prev + 1;
            }
        }
        let end_time = if i + 1 < raw.len() {
            raw[i + 1].time
        } else {
            (audio.duration()).min(ev.time + beat_sec * 2.0)
        };
        let end_step = ((end_time - analysis.beat_phase) / step_sec)
            .round()
            .max(step as f32 + 1.0) as usize;
        let steps = (end_step - step).clamp(1, (subdiv * 8) as usize);
        quant.push((step, ev.pitches.clone()));
        last_step = step + steps;
    }
    let total_steps = last_step.max(subdiv * 4);

    // 展开为每步的候选音列表，再做声部跟踪
    let mut grid: Vec<Vec<(i32, f32)>> = vec![Vec::new(); total_steps];
    for (idx, (step, pitches)) in quant.iter().enumerate() {
        let end = if idx + 1 < quant.len() {
            quant[idx + 1].0.min(total_steps)
        } else {
            total_steps
        };
        let mapped: Vec<(i32, f32)> = pitches
            .iter()
            .map(|&(m, s)| (fold_to_keys(m + shift), s))
            .collect();
        for k in *step..end {
            grid[k] = mapped.clone();
        }
    }

    let part_tracks = assign_parts(&grid, parts);
    let mut part_scores = Vec::new();
    for (p, track) in part_tracks.iter().enumerate() {
        let events = compress_track(track);
        let key_line = render_key_line(&events, subdiv);
        let jianpu_line = render_jianpu_line(&events, subdiv);
        let note_line = render_note_line(&events, subdiv);
        let wav = synthesize_part(&events, step_sec, 60.0 / analysis.bpm);
        let text = format_part_text(p, parts, &source_key, shift, analysis.bpm, &key_line, &jianpu_line, &note_line);
        part_scores.push(PartScore {
            index: p + 1,
            title: part_title(p, parts),
            events,
            key_line,
            jianpu_line,
            note_line,
            note_count: track.iter().filter(|&&m| m >= 0).count(),
            wav,
            text,
        });
    }

    // 合奏试听
    let all_wav = synthesize_together(&part_scores, step_sec, 60.0 / analysis.bpm);

    // 半音残留统计（按原音级）
    let mut pc_counts = [0usize; 12];
    for track in &part_tracks {
        for &m in track {
            if m >= 0 {
                let orig_pc = ((m - shift).rem_euclid(12)) as usize;
                pc_counts[orig_pc] += 1;
            }
        }
    }
    let mut chromatic_count = 0;
    let accidentals = vec![
        ("升C", "#1", "1", "1 或 2", 1usize),
        ("升D", "#2", "2", "2 或 3", 3usize),
        ("升F", "#4", "4", "4 或 5", 6usize),
        ("升G", "#5", "5", "5 或 6", 8usize),
        ("升A", "#6", "6", "6 或 7", 10usize),
    ]
    .into_iter()
    .map(|(cn, jianpu, key, close, pc)| {
        chromatic_count += pc_counts[pc];
        AccidentalRow {
            cn,
            jianpu,
            key,
            close,
            count: pc_counts[pc],
        }
    })
    .collect();

    Score {
        bpm: analysis.bpm,
        duration: audio.duration(),
        source_key,
        source_accidentals: accidental_desc,
        transpose_semitones: shift,
        natural_ratio,
        chromatic_count,
        parts: part_scores,
        all_wav,
        accidentals,
        warnings,
    }
}

/// 起音检测 + 每起音的多音高提取
fn extract_events(analysis: &Analysis, sensitivity: f32, parts: usize) -> Vec<RawEvent> {
    let onset = &analysis.onset;
    if onset.len() < 8 {
        return Vec::new();
    }
    // 5 帧平滑，抑制窄瞬态毛刺
    let mut smooth = vec![0.0f32; onset.len()];
    let last = onset.len() - 1;
    for i in 0..onset.len() {
        smooth[i] = (onset[i.saturating_sub(2)]
            + 2.0 * onset[i.saturating_sub(1)]
            + 3.0 * onset[i]
            + 2.0 * onset[(i + 1).min(last)]
            + onset[(i + 2).min(last)])
            / 9.0;
    }

    let coef = 2.0 / sensitivity.clamp(0.4, 2.5);
    let mut peaks: Vec<(usize, f32)> = Vec::new();
    let win = 22usize;
    for i in 2..smooth.len() - 2 {
        if smooth[i] <= smooth[i - 1] || smooth[i] < smooth[i + 1] {
            continue;
        }
        let a = i.saturating_sub(win);
        let b = (i + win).min(smooth.len());
        let mut sum = 0.0f32;
        let mut sq = 0.0f32;
        for &v in &smooth[a..b] {
            sum += v;
            sq += v * v;
        }
        let n = (b - a) as f32;
        let mean = sum / n;
        let std = (sq / n - mean * mean).max(0.0).sqrt();
        if smooth[i] > mean + coef * std {
            peaks.push((i, smooth[i]));
        }
    }

    // 回退阈值：避免静音或弱信号音频完全无起音
    if peaks.len() < 2 {
        let max_v = smooth.iter().cloned().fold(0.0f32, f32::max);
        for i in 2..smooth.len() - 2 {
            if smooth[i] > max_v * 0.16
                && smooth[i] >= smooth[i - 1]
                && smooth[i] > smooth[i + 1]
            {
                peaks.push((i, smooth[i]));
            }
        }
    }

    // 非极大值抑制：同一音符的起止会产生相邻双峰，只保留更强者
    peaks.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    let min_gap = ((0.10 * analysis.sample_rate as f32 / crate::dsp::HOP as f32).round() as usize).max(5);
    let mut onsets: Vec<usize> = Vec::new();
    for (i, _) in peaks {
        if onsets.iter().all(|&p| i.abs_diff(p) >= min_gap) {
            onsets.push(i);
        }
    }
    onsets.sort_unstable();
    if onsets.is_empty() {
        onsets.push(0);
    }

    let mut events = Vec::with_capacity(onsets.len());
    for (idx, &o) in onsets.iter().enumerate() {
        let end = if idx + 1 < onsets.len() {
            onsets[idx + 1]
        } else {
            smooth.len().min(o + 24)
        };
        // 取起音后 20ms..150ms 的稳定窗口，避开瞬态噪声
        let frame_dt = crate::dsp::HOP as f32 / analysis.sample_rate as f32;
        let s = o + ((0.02 / frame_dt).round() as usize).max(1);
        let e = (o + ((0.14 / frame_dt).round() as usize).max(2))
            .min(end.max(s + 1))
            .min(analysis.frame_pitches.len());
        let mut acc: Vec<(i32, f32)> = Vec::new();
        for f in s..e {
            for p in &analysis.frame_pitches[f] {
                let m = p.midi.round() as i32;
                if let Some(entry) = acc.iter_mut().find(|(pm, _)| *pm == m) {
                    entry.1 += p.strength;
                } else {
                    acc.push((m, p.strength));
                }
            }
        }
        acc.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        let max_s = acc.first().map(|p| p.1).unwrap_or(0.0);
        // 谐波残余强度远低于真基频，按声部数设定相对门限以剔除伪音
        let ratio = match parts {
            1 => 0.70,
            2 => 0.56,
            _ => 0.45,
        };
        let picked: Vec<(i32, f32)> = if max_s < 2.0 {
            Vec::new()
        } else {
            acc.into_iter()
                .filter(|&(m, s)| s >= max_s * ratio && s >= 2.0 && m >= 36 && m <= 96)
                .take(parts.clamp(1, 4))
                .map(|(m, s)| (m, s / max_s.max(0.001)))
                .collect()
        };
        events.push(RawEvent {
            time: analysis.frame_times[o.min(analysis.frame_times.len() - 1)],
            pitches: picked,
        });
    }
    events
}

/// 将音高折叠到计算器音域 C4..A5（60..81），尽量保持接近原八度
fn fold_to_keys(midi: i32) -> i32 {
    let mut m = midi;
    while m < 60 {
        m += 12;
    }
    while m > 81 {
        m -= 12;
    }
    m
}

/// Krumhansl-Schmuckler 调性检测
fn detect_key(events: &[RawEvent]) -> (usize, bool, String) {
    const MAJ: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MIN: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let mut hist = [0.0f32; 12];
    for ev in events {
        for &(m, s) in &ev.pitches {
            hist[(m.rem_euclid(12)) as usize] += 0.5 + s;
        }
    }
    let mean = hist.iter().sum::<f32>() / 12.0;
    let mut best_score = f32::NEG_INFINITY;
    let mut best = (0usize, false);
    for tonic in 0..12 {
        for (minor, profile) in [(false, &MAJ), (true, &MIN)] {
            let mut pmean = 0.0f32;
            for i in 0..12 {
                pmean += profile[(i + tonic) % 12];
            }
            pmean /= 12.0;
            let mut num = 0.0f32;
            let mut da = 0.0f32;
            let mut db = 0.0f32;
            for i in 0..12 {
                let a = hist[i] - mean;
                let b = profile[(i + tonic) % 12] - pmean;
                num += a * b;
                da += a * a;
                db += b * b;
            }
            let score = num / (da * db).sqrt().max(0.001);
            if score > best_score {
                best_score = score;
                best = (tonic, minor);
            }
        }
    }
    let (tonic, minor) = best;
    let signs = if minor { &FLAT_SIGNS } else { &SHARP_SIGNS };
    let count = if minor {
        // 小调调号 = 关系大调（+3 半音）的升号数
        let rel = (tonic + 3) % 12;
        signs.iter().position(|&s| s == rel).unwrap_or(0)
    } else {
        signs.iter().position(|&s| s == tonic).unwrap_or(0)
    };
    let desc = if count == 0 {
        "无升降号".to_string()
    } else if signs == &SHARP_SIGNS {
        format!("{} 个升号（{}）", count, SHARP_NAMES[signs[count - 1]].replace("升", ""))
    } else {
        format!("{} 个降号", count)
    };
    (tonic, minor, desc)
}

/// 选择使音最多落在 13 个自然音键上的移调量
fn best_transpose(events: &[RawEvent]) -> i32 {
    let mut best_shift = 0;
    let mut best_score = f32::NEG_INFINITY;
    for shift in -6i32..=6 {
        let mut score = -0.03 * shift.abs() as f32;
        for ev in events {
            for &(m, s) in &ev.pitches {
                let folded = fold_to_keys(m + shift);
                if KEY_MIDI_SET.contains(&folded) {
                    score += 0.6 + s;
                } else {
                    score -= 0.35 * s;
                }
            }
        }
        if score > best_score {
            best_score = score;
            best_shift = shift;
        }
    }
    best_shift
}

/// 声部跟踪：按音高高低与上一帧邻近度分配至 1~4 个计算器
fn assign_parts(grid: &[Vec<(i32, f32)>], parts: usize) -> Vec<Vec<i32>> {
    let n = grid.len();
    let mut tracks = vec![vec![-1i32; n]; parts];
    let mut prev = vec![None::<i32>; parts];

    for t in 0..n {
        if grid[t].is_empty() {
            for p in 0..parts {
                prev[p] = None;
            }
            continue;
        }
        let mut cands = grid[t].clone();
        cands.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.partial_cmp(&a.1).unwrap()));
        if cands.len() > parts {
            cands.truncate(parts);
        }
        let mut used = vec![false; cands.len()];
        let mut chosen = vec![-1i32; parts];
        for p in 0..parts {
            let idx = match prev[p] {
                Some(last) => {
                    let mut best_i = None;
                    let mut best_d = i32::MAX;
                    for (i, &(m, _)) in cands.iter().enumerate() {
                        if used[i] {
                            continue;
                        }
                        let d = (m - last).abs() + (p * 2) as i32;
                        if d < best_d {
                            best_d = d;
                            best_i = Some(i);
                        }
                    }
                    best_i
                }
                None => (0..cands.len()).find(|&i| !used[i]),
            };
            if let Some(i) = idx {
                used[i] = true;
                chosen[p] = cands[i].0;
            }
        }
        // 保证高声部音高不低于低声部
        for p in 1..parts {
            if chosen[p] >= 0 && chosen[p - 1] >= 0 && chosen[p] > chosen[p - 1] {
                chosen.swap(p - 1, p);
            }
        }
        for p in 0..parts {
            tracks[p][t] = chosen[p];
            prev[p] = if chosen[p] >= 0 { Some(chosen[p]) } else { None };
        }
    }
    tracks
}

fn compress_track(track: &[i32]) -> Vec<NoteEvent> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < track.len() {
        let m = track[i];
        let mut j = i + 1;
        while j < track.len() && track[j] == m {
            j += 1;
        }
        out.push(NoteEvent { midi: m, steps: j - i });
        i = j;
    }
    out
}

/// 就近取键：半音或越界音高映射到最接近的自然音键（等距时取较低键）
fn key_label(midi: i32) -> &'static str {
    KEY_TABLE
        .iter()
        .min_by_key(|k| (k.midi - midi).abs())
        .map(|k| k.label)
        .unwrap_or("?")
}

fn note_name(midi: i32) -> String {
    let pc = midi.rem_euclid(12) as usize;
    let oct = midi / 12 - 1;
    format!("{}{}", SYMBOL_NAMES[pc], oct)
}

fn jianpu_name(midi: i32) -> String {
    let pc = midi.rem_euclid(12) as usize;
    let oct = midi / 12 - 1;
    let base = match pc {
        0 => "1", 2 => "2", 4 => "3", 5 => "4", 7 => "5", 9 => "6", 11 => "7",
        1 => "#1", 3 => "#2", 6 => "#4", 8 => "#5", 10 => "#6",
        _ => "1",
    };
    let mark = match oct {
        4 => "",
        5 => "'",
        _ if oct < 4 => ",",
        _ => "''",
    };
    format!("{base}{mark}")
}

fn render_line(events: &[NoteEvent], subdiv: usize, fmt: impl Fn(i32) -> String) -> String {
    let bar = (subdiv * 4).max(1);
    let mut out = String::new();
    let mut step = 0usize;
    let mut first = true;
    for ev in events {
        let tok = if ev.midi < 0 {
            "_".to_string()
        } else {
            fmt(ev.midi)
        };
        if !first {
            out.push(' ');
        }
        first = false;
        out.push_str(&tok);
        for _ in 1..ev.steps {
            out.push_str(" ·");
        }
        step += ev.steps;
        if step % bar == 0 {
            out.push_str(" |");
        }
    }
    out
}

fn render_key_line(events: &[NoteEvent], subdiv: usize) -> String {
    render_line(events, subdiv, |m| key_label(m).to_string())
}

/// 等宽点阵排版：每格 1 字符、每 cols 格一行，对标手写计算器谱
/// 按键谱专用：· → .，丢掉小节线 |，直接连写不插空格
fn grid_lines(line: &str, cols: usize) -> String {
    let mut out = String::new();
    let mut col = 0;
    for tok in line.split_whitespace() {
        if tok == "|" {
            continue;
        }
        if col == cols {
            out.push('\n');
            col = 0;
        }
        out.push(match tok {
            "·" => '.',
            other => other.chars().next().unwrap_or('.'),
        });
        col += 1;
    }
    out
}

/// 多字符谱（简谱/音名谱）按每 cols 格折行，保留空格分隔
fn wrap_lines(line: &str, cols: usize) -> String {
    let mut out = String::new();
    let mut col = 0;
    for tok in line.split_whitespace() {
        if tok == "|" {
            continue;
        }
        if col == cols {
            out.push('\n');
            col = 0;
        }
        if col > 0 {
            out.push(' ');
        }
        out.push_str(tok);
        col += 1;
    }
    out
}

fn render_jianpu_line(events: &[NoteEvent], subdiv: usize) -> String {
    render_line(events, subdiv, jianpu_name)
}

fn render_note_line(events: &[NoteEvent], subdiv: usize) -> String {
    render_line(events, subdiv, note_name)
}

fn part_title(index: usize, total: usize) -> String {
    let names = ["计算器 1 · 主旋律", "计算器 2 · 和声", "计算器 3 · 内声部", "计算器 4 · 低音"];
    if total == 1 {
        "单计算器 · 主旋律".to_string()
    } else {
        names[index.min(3)].to_string()
    }
}

fn format_part_text(
    idx: usize,
    total: usize,
    source_key: &str,
    shift: i32,
    bpm: f32,
    key_line: &str,
    jianpu_line: &str,
    note_line: &str,
) -> String {
    format!(
        "计算器谱 · {}\nBPM {:.0} | 原调 {} | 移调 {:+} 半音\n\n\
【计算器按键谱（每行 16 格 = 1 小节，照行往下按）】\n{}\n\n\
【简谱（含升降号）】\n{}\n\n\
【音名谱】\n{}\n\n\
记号：. = 空位/延音（不按键，保持上一键），_ = 休止\n\
键位：1 2 3 4 5 6 7 8 9 ÷ × - + = C4 D4 E4 F4 G4 A4 B4 C5 D5 E5 F5 G5 A5\n",
        part_title(idx, total), bpm, source_key, shift,
        grid_lines(key_line, 16), wrap_lines(jianpu_line, 16), wrap_lines(note_line, 16)
    )
}

/// 合成计算器压电蜂鸣音色：基频 + 少量泛音 + 快速起音/衰减包络
fn synth_note(buf: &mut [f32], start: f32, dur: f32, midi: i32, amp: f32, sr: u32) {
    if midi < 0 || dur <= 0.0 {
        return;
    }
    let freq = 440.0 * 2.0f32.powf((midi - 69) as f32 / 12.0);
    let s0 = (start * sr as f32) as usize;
    let len = ((dur * sr as f32) as usize).min(buf.len().saturating_sub(s0));
    if len == 0 {
        return;
    }
    let attack = (0.004 * sr as f32) as usize;
    let release = (0.018 * sr as f32) as usize;
    for i in 0..len {
        let t = i as f32 / sr as f32;
        let w = 2.0 * std::f32::consts::PI * freq * t;
        let tone = w.sin() + 0.26 * (2.0 * w).sin() + 0.10 * (3.0 * w).sin() + 0.04 * (5.0 * w).sin();
        let env = if i < attack {
            i as f32 / attack.max(1) as f32
        } else if i > len.saturating_sub(release) {
            (len - i) as f32 / release.max(1) as f32
        } else {
            1.0
        };
        let decay = 0.72 + 0.28 * (-t * 3.0).exp();
        buf[s0 + i] += tone * env * decay * amp;
    }
}

fn synthesize_part(events: &[NoteEvent], step_sec: f32, beat_sec: f32) -> Vec<u8> {
    let max_sec = 60.0;
    let end_sec = (events.iter().map(|e| e.steps).sum::<usize>() as f32 * step_sec).min(max_sec);
    let mut buf = vec![0.0f32; (end_sec * TARGET_SR as f32) as usize];
    let mut t = 0.0f32;
    for ev in events {
        let dur = ev.steps as f32 * step_sec;
        if ev.midi >= 0 {
            let note_dur = (dur * 0.90).min(beat_sec * 3.0);
            synth_note(&mut buf, t, note_dur, ev.midi, 0.20, TARGET_SR);
        }
        t += dur;
        if t >= max_sec {
            break;
        }
    }
    encode_wav(&buf, TARGET_SR)
}

fn synthesize_together(parts: &[PartScore], step_sec: f32, beat_sec: f32) -> Vec<u8> {
    let max_sec = 60.0;
    let len = parts
        .iter()
        .map(|p| p.events.iter().map(|e| e.steps).sum::<usize>())
        .max()
        .unwrap_or(0) as f32
        * step_sec;
    let mut buf = vec![0.0f32; (len.min(max_sec) * TARGET_SR as f32) as usize];
    let amp = 0.20 / (parts.len() as f32).sqrt();
    for part in parts {
        let mut t = 0.0f32;
        for ev in &part.events {
            let dur = ev.steps as f32 * step_sec;
            if ev.midi >= 0 {
                let note_dur = (dur * 0.90).min(beat_sec * 3.0);
                synth_note(&mut buf, t, note_dur, ev.midi, amp, TARGET_SR);
            }
            t += dur;
            if t >= max_sec {
                break;
            }
        }
    }
    encode_wav(&buf, TARGET_SR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_table_matches_user_spec() {
        assert_eq!(KEY_TABLE[0].label, "1");
        assert_eq!(KEY_TABLE[0].midi, 60); // C4 = Do
        assert_eq!(KEY_TABLE[6].midi, 71); // B4 = Si
        assert_eq!(KEY_TABLE[7].midi, 72); // C5 = Do
        assert_eq!(KEY_TABLE[12].label, "+");
        assert_eq!(KEY_TABLE[12].midi, 81); // A5
    }

    #[test]
    fn fold_keeps_in_range() {
        assert_eq!(fold_to_keys(48), 60);
        assert_eq!(fold_to_keys(93), 81);
        assert_eq!(fold_to_keys(61), 61);
    }

    #[test]
    fn jianpu_shows_sharps() {
        assert_eq!(jianpu_name(61), "#1"); // 升C
        assert_eq!(jianpu_name(63), "#2"); // 升D
        assert_eq!(jianpu_name(72), "1'");
    }

    #[test]
    fn key_label_falls_back_to_nearest_key() {
        assert_eq!(key_label(61), "1");  // 升C → 1
        assert_eq!(key_label(66), "4");  // 升F → 4（等距取低）
        assert_eq!(key_label(78), "×");  // 升F5 → ×
        assert_eq!(key_label(93), "+");  // 超出上界 → +
        assert_eq!(key_label(48), "1");  // 超出下界 → 1
    }

    #[test]
    fn grid_lines_aligns_to_fixed_columns() {
        let line = "6 · · · 3 · · · 4 · · · 6 · · - | · 2 3";
        assert_eq!(grid_lines(line, 16), "6...3...4...6..-\n.23");
        assert_eq!(wrap_lines("6 · · · 3", 3), "6 · ·\n· 3");
    }
}
