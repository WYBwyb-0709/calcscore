//! 服务端渲染的纯 HTML/CSS 界面（移动端优先，零 JavaScript）。
//! 性能取向：零动画、零 box-shadow、零外链资源；立体感全部由 border 实现，
//! 用最少的 CSS 与 DOM 节点换取清爽的「工程仪器 / 计算器按键」观感。

use crate::notation::{Score, KEY_TABLE, SOLFEGE, SYMBOL_NAMES};

const CSS: &str = r#"
:root{--bg:#f2eef8;--sheet:#fbfaff;--well:#ebe5f5;--ink:#251c36;--ink2:#655a7a;--line:#d8cfe8;
--key-edge:#cbbce3;--key:#f0e9f8;--accent:#7b3fc4;--accent-d:#5a2a96;--accent-s:#f1e7fb;
--ok:#5b48b0;--ok-s:#eae6fb;--lcd:#241a35;--lcd-ink:#dcc9f7;
--mono:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;
--sans:-apple-system,BlinkMacSystemFont,"PingFang SC","Microsoft YaHei",system-ui,sans-serif}
*{box-sizing:border-box}
html{font-size:16px;-webkit-text-size-adjust:100%}
body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.6 var(--sans)}
a{color:var(--accent)}
.wrap{max-width:1160px;margin:auto;padding:0 16px 40px}
header{display:flex;align-items:center;gap:13px;padding:20px 0 14px;border-bottom:3px double var(--line)}
.mark{width:44px;height:44px;flex:none;background:var(--ink);color:var(--sheet);border-radius:5px;
border-bottom:4px solid var(--accent);display:grid;place-items:center;font:700 1.15rem var(--mono)}
.eyebrow{font:600 .66rem var(--mono);letter-spacing:.14em;color:var(--ink2)}
h1{margin:1px 0 0;font-size:1.4rem;letter-spacing:.03em}
.sub{margin:0;color:var(--ink2);font-size:.82rem}
.layout{display:grid;gap:16px;margin-top:16px}
.card{background:var(--sheet);border:1px solid var(--line);border-radius:5px;padding:16px}
.step{display:flex;align-items:baseline;gap:9px;margin:0 0 12px;padding-bottom:8px;border-bottom:1px solid var(--line)}
.step i{font:700 .74rem var(--mono);font-style:normal;background:var(--ink);color:var(--sheet);padding:1px 6px;border-radius:2px}
h2{font-size:1rem;margin:0}
h3{font:600 .74rem var(--mono);letter-spacing:.12em;color:var(--ink2);margin:20px 0 8px;text-transform:uppercase}
.upload{border:1px dashed var(--line);background:var(--well);border-radius:4px;padding:16px 13px;margin-bottom:14px}
.upload input[type=file]{width:100%;font-size:.82rem;color:var(--ink2)}
.upload input[type=file]::file-selector-button{font:inherit;font-weight:700;background:var(--ink);color:var(--sheet);
border:0;border-radius:3px;padding:8px 12px;margin-right:10px;cursor:pointer}
.hint{font-size:.75rem;color:var(--ink2);margin:6px 0 0}
.field{margin:0 0 15px}
.label{display:block;font-size:.82rem;font-weight:700;margin-bottom:7px}
.label em{font:400 .65rem var(--mono);color:var(--ink2);margin-left:5px}
.choices{display:grid;grid-template-columns:repeat(4,1fr);gap:7px}
.choices.two{grid-template-columns:repeat(2,1fr)}
.choice{position:relative}
.choice input{position:absolute;inset:0;opacity:0;margin:0;cursor:pointer}
.choice span{display:flex;flex-direction:column;align-items:center;justify-content:center;min-height:62px;
border:1px solid var(--line);border-bottom:3px solid var(--key-edge);border-radius:4px;background:var(--key);
font-weight:800;font-size:1.05rem;cursor:pointer}
.choice span small{font-size:.64rem;font-weight:500;color:var(--ink2);margin-top:2px}
.choice input:checked+span{border-color:var(--accent);background:var(--accent-s);color:var(--accent)}
.choice input:checked+span small{color:var(--accent)}
.choice input:focus-visible+span{outline:2px solid var(--ink);outline-offset:2px}
select{width:100%;background:var(--sheet);color:var(--ink);border:1px solid var(--line);border-radius:4px;
padding:10px;font:inherit;font-size:.9rem}
input[type=range]{width:100%;accent-color:var(--accent);cursor:pointer}
.btn{display:block;width:100%;border:0;border-bottom:3px solid var(--accent-d);border-radius:4px;background:var(--accent);
color:#fff;font:inherit;font-weight:800;font-size:1rem;letter-spacing:.06em;padding:13px;cursor:pointer;
margin-top:8px;text-align:center}
.btn:hover{background:var(--accent-d)}
.export{display:flex;gap:8px;margin-top:10px}
.export .btn{flex:1;margin-top:0;font-size:.86rem;padding:11px 6px}
.btn.ghost{background:var(--sheet);color:var(--ink);border:1px solid var(--line);border-bottom:3px solid var(--line);
font-size:.9rem;letter-spacing:0}
details{border:1px solid var(--line);border-radius:4px;background:var(--well);margin:9px 0}
summary{cursor:pointer;padding:10px 12px;font-weight:700;font-size:.86rem}
summary::after{content:"+";float:right;color:var(--accent);font-family:var(--mono)}
details[open] summary::after{content:"-"}
details[open] summary{border-bottom:1px solid var(--line)}
.dbody{padding:10px 12px 12px;font-size:.84rem;color:var(--ink2)}
.dbody b{color:var(--ink)}
.keys{display:flex;flex-wrap:wrap;gap:6px;margin:8px 0}
.k{display:flex;flex-direction:column;align-items:center;justify-content:center;min-width:58px;height:50px;
border:1px solid var(--line);border-bottom:3px solid var(--key-edge);border-radius:4px;background:var(--key);
font:700 1.05rem var(--mono)}
.k:nth-child(n+10){background:var(--accent-s);border-color:var(--accent);color:var(--accent)}
.k small{font:400 .62rem var(--sans);color:var(--ink2)}
table{width:100%;border-collapse:collapse;font-size:.82rem;margin:8px 0}
th,td{text-align:left;padding:7px 8px;border-bottom:1px solid var(--line)}
th{background:var(--ink);color:var(--sheet);font-size:.74rem}
td b{color:var(--accent)}
.copy{font-size:.86rem;color:var(--ink2);margin:8px 0}
.chip{display:inline-block;font:400 .74rem var(--mono);background:var(--well);border:1px solid var(--line);
border-radius:3px;padding:3px 8px;margin:0 5px 5px 0}
.tag{font:600 .7rem var(--mono);color:var(--ok);background:var(--ok-s);border:1px solid var(--ok);
border-radius:3px;padding:2px 8px;white-space:nowrap}
.file{font:.74rem var(--mono);color:var(--ink2);margin:5px 0 0;word-break:break-all}
.stats{display:grid;grid-template-columns:repeat(2,1fr);gap:8px;margin:14px 0}
.stat{background:var(--lcd);border-radius:4px;padding:9px 11px}
.stat b{display:block;font:700 1.1rem var(--mono);color:var(--lcd-ink)}
.stat span{font-size:.68rem;color:#b8a6d6}
.player{background:var(--well);border:1px solid var(--line);border-radius:4px;padding:10px;margin:10px 0}
audio{width:100%;height:36px;display:block;accent-color:var(--accent)}
.part-head{display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap}
.warn{background:var(--accent-s);border:1px solid var(--accent);color:var(--accent);border-radius:4px;
padding:10px 12px;font-size:.84rem;margin:12px 0}
.err{background:var(--sheet);border:1px solid var(--accent);border-left:4px solid var(--accent);padding:16px;margin-top:16px}
.score-scroll{overflow-x:auto;background:var(--well);border:1px solid var(--line);border-radius:4px;
padding:11px 9px;-webkit-overflow-scrolling:touch}
pre.score-text{margin:0;white-space:pre;font:400 .9rem/1.85 var(--mono)}
.quick{background:var(--lcd);border-radius:4px;padding:8px 10px;color:var(--lcd-ink);
font:700 1.12rem/1.9 var(--mono);letter-spacing:.13em;counter-reset:ql}
.qline{padding:1px 0;border-bottom:1px solid #3a2d52;white-space:nowrap}
.qline:last-child{border-bottom:0}
.qline::before{counter-increment:ql;content:counter(ql,decimal-leading-zero) " ";color:#9280b0;
font-size:.68rem;letter-spacing:0;vertical-align:2px}
.qline em{font-style:normal;background:var(--accent);color:#fff;border-radius:2px}
.qline i{font-style:normal;color:#9280b0}
footer{text-align:center;font:.68rem var(--mono);letter-spacing:.06em;color:var(--ink2);
margin-top:22px;padding-top:12px;border-top:1px solid var(--line)}
@media(min-width:900px){
  .wrap{padding:0 28px 48px}
  h1{font-size:1.6rem}
  .layout{grid-template-columns:370px 1fr;gap:20px;margin-top:20px;align-items:start}
  .side{position:sticky;top:18px}
  .stats{grid-template-columns:repeat(4,1fr)}
  .card{padding:20px}
}
"#;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page(title: &str, body: String) -> String {
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover\">\
<meta name=\"theme-color\" content=\"#f2eef8\"><title>{title} · 计算器谱工坊</title>\
<style>{CSS}</style></head><body><div class=\"wrap\">{body}\
<footer>CALC-SCORE · RUST ENGINE · PURE HTML/CSS · ZERO JAVASCRIPT</footer></div></body></html>"
    )
}

fn header() -> String {
    "<header><div class=\"mark\">CS</div><div><div class=\"eyebrow\">CALC-SCORE · MODEL 13</div>\
<h1>计算器谱工坊</h1><p class=\"sub\">导入音频 → 自动生成 1~4 台计算器合奏谱</p></div></header>".into()
}

fn key_reference() -> String {
    let mut out = String::from("<div class=\"keys\">");
    for k in KEY_TABLE.iter() {
        out.push_str(&format!(
            "<span class=\"k\">{}{}<small>{} · {}</small></span>",
            k.label,
            if k.label.len() > 1 { " " } else { "" },
            note_short(k.midi),
            k.jianpu
        ));
    }
    out.push_str("</div>");
    out
}

fn note_short(midi: i32) -> String {
    format!("{}{}", SYMBOL_NAMES[(midi.rem_euclid(12)) as usize], midi / 12 - 1)
}

fn accidental_reference() -> String {
    let scale = [0usize, 2, 4, 5, 7, 9, 11, 0, 2, 4, 5, 7, 9]
        .iter()
        .map(|&pc| SOLFEGE[pc])
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "<p>13 键唱名：<b>{scale}</b>（依次对应 1 2 3 4 5 6 7 8 9 ÷ × - +）</p>\
<table><tr><th>音名</th><th>简谱记号</th><th>计算器键</th><th>说明</th></tr>\
<tr><td><b>升C (C♯)</b></td><td>#1</td><td>按 1</td><td>计算器无半音键，按 1 发 C4，整体移调后可避开</td></tr>\
<tr><td><b>升D (D♯)</b></td><td>#2</td><td>按 2</td><td>按 2 发 D4，或按 3 发 E4 近似</td></tr>\
<tr><td><b>升F (F♯)</b></td><td>#4</td><td>按 4</td><td>按 4 发 F4，或按 5 发 G4 近似</td></tr>\
<tr><td><b>升G (G♯)</b></td><td>#5</td><td>按 5</td><td>按 5 发 G4，或按 6 发 A4 近似</td></tr>\
<tr><td><b>升A (A♯)</b></td><td>#6</td><td>按 6</td><td>按 6 发 A4，或按 7 发 B4 近似</td></tr></table>",
        scale = scale
    )
}

pub fn render_home() -> String {
    let body = format!(
        "{header}\
<div class=\"layout\"><div class=\"side\"><div class=\"card\">\
<div class=\"step\"><i>01</i><h2>导入音频</h2></div>\
<form action=\"/analyze\" method=\"post\" enctype=\"multipart/form-data\">\
<div class=\"upload\"><input type=\"file\" name=\"audio\" accept=\"audio/*,.mp3,.wav,.m4a,.flac,.ogg,.aac\" required>\
<p class=\"hint\">支持 MP3 / WAV / M4A / FLAC / OGG / AAC，最大 40MB、180 秒</p></div>\
<div class=\"step\"><i>02</i><h2>编配设置</h2></div>\
<div class=\"field\"><span class=\"label\">计算器数量 <em>PARTS</em></span><div class=\"choices\">\
<label class=\"choice\"><input type=\"radio\" name=\"parts\" value=\"1\" checked><span>1 台<small>主旋律</small></span></label>\
<label class=\"choice\"><input type=\"radio\" name=\"parts\" value=\"2\"><span>2 台<small>旋律+和声</small></span></label>\
<label class=\"choice\"><input type=\"radio\" name=\"parts\" value=\"3\"><span>3 台<small>三声部</small></span></label>\
<label class=\"choice\"><input type=\"radio\" name=\"parts\" value=\"4\"><span>4 台<small>四声部</small></span></label>\
</div></div>\
<div class=\"field\"><span class=\"label\">升降号处理 <em>KEY</em></span><div class=\"choices two\">\
<label class=\"choice\"><input type=\"radio\" name=\"transpose\" value=\"auto\" checked><span>智能移调<small>尽量消除升C升D</small></span></label>\
<label class=\"choice\"><input type=\"radio\" name=\"transpose\" value=\"keep\"><span>保留原调<small>明确标出升降号</small></span></label>\
</div></div>\
<div class=\"field\"><label class=\"label\" for=\"grid\">节奏网格 <em>GRID</em></label>\
<select id=\"grid\" name=\"grid\"><option value=\"standard\" selected>标准 · 十六分音符</option>\
<option value=\"loose\">宽松 · 八分音符（简单）</option>\
<option value=\"fine\">精细 · 三十二分音符（密集）</option></select></div>\
<div class=\"field\"><label class=\"label\" for=\"sens\">起音灵敏度 <em>SENSITIVITY</em></label>\
<input id=\"sens\" type=\"range\" name=\"sensitivity\" min=\"0.5\" max=\"2.0\" step=\"0.1\" value=\"1.0\"></div>\
<button class=\"btn\" type=\"submit\">生成计算器谱 →</button>\
</form></div>\
<details><summary>计算器键位表（1~9 按哆来咪发嗦啦西哆）</summary><div class=\"dbody\">\
<p>键位按你指定的顺序：<b>1=C4(Do) … 7=B4(Si) 8=C5(Do) 9=D5(Re)</b>；\
运算符按计算器右列自上而下接续，构成连续大调音阶。</p>{keys}</div></details>\
<details><summary>升 C、升 D 等半音怎么处理？</summary><div class=\"dbody\">\
<p>计算器只有 13 个自然音键，没有独立的黑键。软件会先检测原曲调性（如 G 大调、升 F 小调），\
<b>智能移调</b>把整首歌移到与自然音键重合度最高的调，让升 C / 升 D 等尽量变成普通键；\
无法消除的半音则用 <b>#1、#2、#4、#5、#6</b> 标出并给出就近按键。</p>{acc}</div></details>\
</div><div class=\"card\">\
<div class=\"step\"><i>03</i><h2>使用说明</h2></div>\
<p class=\"copy\">1. 选择一段旋律清晰的音频（人声哼唱、单声部乐器、钢琴曲均可）。</p>\
<p class=\"copy\">2. 选择要编配的计算器台数：1 台只出主旋律，2~4 台自动做多声部分配与声部跟踪。</p>\
<p class=\"copy\">3. 生成后可查看计算器按键谱、简谱、音名谱，直接在线试听并下载文本谱。</p>\
<h3>谱面记号 / LEGEND</h3>\
<span class=\"chip\">1 2 3 … ÷ × - +</span><span class=\"chip\">· 延音</span>\
<span class=\"chip\">_ 休止</span><span class=\"chip\">| 小节线</span><span class=\"chip\">#1 升C</span>\
<h3>算法流程 / PIPELINE</h3>\
<p class=\"copy\">解码重采样 → 2048 点 FFT 与频谱白化 → 谐波匹配多基频估计（最多 4 音） → \
谱通量起音检测与自相关 BPM → 调性识别与最优移调 → 声部跟踪与节拍量化 → 键谱生成与蜂鸣音色试听。</p>\
<h3>版本 / VERSION</h3>\
<a class=\"btn ghost\" href=\"/update/check\">检查更新 · v1.0.2</a>\
</div></div>",
        header = header(),
        keys = key_reference(),
        acc = accidental_reference()
    );
    page("导入音频", body)
}

/// 手机直读谱：等宽点阵，每行 16 格（1 小节），. 占位、运算符高亮，与手写计算器谱同版式
fn render_quick_score(line: &str) -> String {
    const COLS: usize = 16;
    let mut out = String::from("<div class=\"quick\">");
    let mut row = String::new();
    let mut col = 0;
    let flush = |row: &mut String, out: &mut String| {
        if !row.is_empty() {
            out.push_str("<div class=\"qline\">");
            out.push_str(row);
            out.push_str("</div>");
            row.clear();
        }
    };
    for tok in line.split_whitespace() {
        if tok == "|" {
            continue;
        }
        match tok {
            "·" => row.push('.'),
            "_" => row.push_str("<i>_</i>"),
            "÷" | "×" | "-" | "+" => {
                row.push_str("<em>");
                row.push_str(tok);
                row.push_str("</em>");
            }
            other => row.push_str(other),
        }
        col += 1;
        if col == COLS {
            flush(&mut row, &mut out);
            col = 0;
        }
    }
    flush(&mut row, &mut out);
    out.push_str("</div>");
    out
}

pub fn render_result(token: &str, score: &Score, filename: &str) -> String {
    let shift_str = if score.transpose_semitones == 0 {
        "0 半音".to_string()
    } else {
        format!("{:+?} 半音", score.transpose_semitones)
    };
    let mut body = format!(
        "{header}<div class=\"card\">\
<div class=\"part-head\"><div><div class=\"eyebrow\">ANALYSIS REPORT</div><h2>转谱完成</h2>\
<p class=\"file\">来源：{filename}</p></div><span class=\"tag\">{parts} 台计算器</span></div>\
<div class=\"stats\">\
<div class=\"stat\"><b>{bpm:.0} BPM</b><span>检测到速度</span></div>\
<div class=\"stat\"><b>{dur:.1} s</b><span>音频时长</span></div>\
<div class=\"stat\"><b>{skey}</b><span>原曲调性 · {sacc}</span></div>\
<div class=\"stat\"><b>{shift}</b><span>移调 · 自然音 {ratio:.0}%</span></div>\
</div>\
<div class=\"player\"><audio controls preload=\"none\" src=\"/wav/{token}/all\"></audio>\
<p class=\"hint\">全部计算器合奏试听（蜂鸣音色）</p></div>\
<div class=\"export\">\
<a class=\"btn\" href=\"/download/{token}/all?fmt=png\">保存 PNG 图片</a>\
<a class=\"btn ghost\" href=\"/download/{token}/all?fmt=pdf\">保存 PDF</a></div>\
<p class=\"hint\">存到手机「下载 / CalcScore」文件夹并直接打开 · <a href=\"/download/{token}/all\">下载 TXT</a></p>\
<a class=\"btn ghost\" href=\"/\">← 重新导入音频</a></div>",
        header = header(),
        parts = score.parts.len(),
        filename = esc(filename),
        bpm = score.bpm,
        dur = score.duration,
        skey = score.source_key,
        sacc = score.source_accidentals,
        shift = shift_str,
        ratio = score.natural_ratio * 100.0,
        token = token
    );

    if !score.warnings.is_empty() {
        body.push_str("<div class=\"warn\">");
        for w in &score.warnings {
            body.push_str(&esc(w));
        }
        body.push_str("</div>");
    }

    for part in &score.parts {
        body.push_str(&format!(
            "<div class=\"card\"><div class=\"part-head\"><div><div class=\"eyebrow\">CALC {idx:02}</div>\
<h2>{title}</h2></div><span class=\"tag\">{count} 个音符</span></div>\
<div class=\"player\"><audio controls preload=\"none\" src=\"/wav/{token}/{idx}\"></audio></div>\
<details open><summary>计算器谱（每行 16 格，照着按）</summary><div class=\"dbody\">\
{quick}<p class=\"hint\">每行 16 格 = 1 小节，. 为空位/延音，_ 为休止；手机无需左右滑动</p></div></details>\
<details><summary>简谱（含升 C / 升 D 等升降号）</summary><div class=\"dbody\">\
<div class=\"score-scroll\"><pre class=\"score-text\">{jianpu}</pre></div></div></details>\
<details><summary>音名谱（含八度）</summary><div class=\"dbody\">\
<div class=\"score-scroll\"><pre class=\"score-text\">{notes}</pre></div></div></details>\
<p class=\"hint\"><a href=\"/download/{token}/part/{idx}\">下载本计算器谱面 TXT</a></p></div>",
            title = part.title,
            count = part.note_count,
            token = token,
            idx = part.index,
            quick = render_quick_score(&part.key_line),
            jianpu = esc(&part.jianpu_line),
            notes = esc(&part.note_line)
        ));
    }

    body.push_str("<div class=\"card\"><div class=\"step\"><i>!</i><h2>升 C / 升 D 等半音 → 计算器键对照</h2></div>");
    body.push_str("<p class=\"hint\" style=\"margin:0 0 8px\">本谱中半音残留共 <b>");
    body.push_str(&score.chromatic_count.to_string());
    body.push_str("</b> 个。计算器无黑键，半音以 # 记号标注并就近取键；选择「智能移调」可最大限度把升 C、升 D 等转成自然音键。</p>");
    body.push_str("<table><tr><th>半音名</th><th>简谱</th><th>对应键</th><th>近似发音</th><th>本谱出现</th></tr>");
    for row in &score.accidentals {
        body.push_str(&format!(
            "<tr><td><b>{}</b></td><td>{}</td><td>按 <b>{}</b></td><td>{}</td><td>{}</td></tr>",
            row.cn, row.jianpu, row.key, row.close, row.count
        ));
    }
    body.push_str("</table></div>");

    body.push_str(&format!(
        "<div class=\"card\"><div class=\"step\"><i>13</i><h2>13 键音高总表</h2></div>\
<p class=\"hint\" style=\"margin:0 0 6px\">1~9 按哆来咪发嗦啦西哆排布，运算符接续高音区</p>{}</div>",
        key_reference()
    ));

    page("转谱结果", body)
}

pub fn render_error(msg: &str) -> String {
    page(
        "出错了",
        format!("{header}<div class=\"err\"><b>处理失败</b><p>{msg}</p></div>\
<a class=\"btn ghost\" href=\"/\">← 返回重新上传</a>", header = header(), msg = esc(msg)),
    )
}
