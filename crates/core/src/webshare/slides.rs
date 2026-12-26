//! Slides as a page (`webshare`), shown in a browser. A click on a point, a picture or the line at the foot opens the
//! PDF beside the slide, at the sentence or the figure; a click anywhere else goes on, as the arrow keys do.
//!
//! Unlike the file for PowerPoint (`pptx`), which has one shape, a slide here is laid out where it is shown: it fills
//! a projector of 4:3 and a screen of 16:9, and what the PDF beside it leaves. The script takes the largest letters
//! at which the points fit, the picture beside or under them, whichever leaves it larger; the person's own size
//! (A− A+) is on top of that, and points that no longer fit are scrolled, never cut.
//!
//! The same page is what is read after class: every slide under the other in one page to scroll, with what was said
//! to it and what there is beyond it (`Slide::more`), which is not shown while presenting. `#read` at the end of the
//! address opens it so, and a telephone does by itself. A look (`LOOKS`) is colours, fonts and small marks.

use super::html::Html;
use super::{PANEL_SCRIPT, PANEL_STYLE, escape, link, panel};
use crate::{ai, markdown};
use crate::pptx::Picture;

/// The looks: the key a caller names one by, its name, and in English.
pub const LOOKS: [(&str, &str, &str); 4] = [("default", "默认", "Default"), ("lecture", "课堂", "Classroom"), ("dark", "深色", "Dark"), ("journal", "期刊", "Journal")];

/// A link of a slide to a place in a PDF.
#[derive(Clone, Debug, Default)]
pub struct Lead {
    pub href: String,
    /// `p.5`, beside the point.
    pub page: String,
    /// Over the PDF once it is open: the paper and the page.
    pub what: String,
    /// The sentence it rests on.
    pub quote: String,
}

#[derive(Default)]
pub struct Point {
    pub text: String,
    /// 1 for one under the point before.
    pub level: usize,
    pub leads: Vec<Lead>,
}

#[derive(Default)]
pub struct Slide {
    pub title: String,
    pub points: Vec<Point>,
    pub picture: Option<(Picture, Option<Lead>)>,
    pub caption: String,
    /// The line at the foot.
    pub source: String,
    pub source_lead: Option<Lead>,
    pub notes: String,
    /// For reading after class, as HTML.
    pub more: String,
}

impl Slide {
    /// A title and nothing else: where a part of the talk begins.
    pub fn opens(&self) -> bool {
        self.points.is_empty() && self.picture.is_none()
    }
}

pub struct Deck {
    pub title: String,
    pub subtitle: String,
    /// Of the title page, as `Slide`'s.
    pub notes: String,
    pub more: String,
    pub en: bool,
    pub slides: Vec<Slide>,
}

const STYLE: &str = ":root{--sans:'Helvetica Neue',Arial,'PingFang SC','Microsoft YaHei',sans-serif;--u:1px;--z:1;--s:24;--pdf:52vw}\
body{--paper:#fff;--ink:#1f2328;--soft:#656d76;--line:#dfe2e6;--accent:#2f5ba8;--mark:#fff0b8;--head:var(--sans);--weight:700;color-scheme:light}\
body[data-look=lecture]{--paper:#fbfaf6;--ink:#1f2430;--soft:#6b7280;--line:#ded8c8;--accent:#9a3412;--mark:#fbe7a8;--weight:800}\
body[data-look=dark]{--paper:#15171c;--ink:#eceae4;--soft:#a2a8b3;--line:#363a43;--accent:#8ab4f8;--mark:#4a4320;color-scheme:dark}\
body[data-look=journal]{--paper:#fffefb;--ink:#22201d;--soft:#6f6a62;--line:#d8d2c6;--accent:#7a1f2b;--mark:#f6e6c4;--head:Georgia,'Times New Roman','Songti SC',SimSun,serif;--sans:Georgia,'Times New Roman','Songti SC',SimSun,serif;--weight:600}\
*{box-sizing:border-box}html{height:100%}body{margin:0;height:100%;background:var(--paper);color:var(--ink);font:16px/1.4 var(--sans);overflow:hidden}\
header{position:fixed;top:0;left:0;right:0;height:38px;z-index:10;display:flex;align-items:center;gap:6px;padding:0 12px;font-size:13px;color:var(--soft);background:var(--paper);border-bottom:1px solid var(--line);overflow-x:auto}body.beside header{right:var(--pdf)}\
header .n{flex:1;white-space:nowrap}header button,header select{flex:none;font:inherit;color:var(--ink);background:none;border:1px solid var(--line);border-radius:6px;padding:3px 9px;cursor:pointer;white-space:nowrap}header button.on{border-color:var(--accent);color:var(--accent)}header select option{color:#111;background:#fff}\
:fullscreen header{transform:translateY(-100%);transition:transform .2s}:fullscreen header.near,:fullscreen header:focus-within{transform:none}\
main{height:100%;padding-top:38px}:fullscreen main{padding-top:0}body.beside main{padding-right:var(--pdf)}\
.slide{display:none;height:100%;flex-direction:column}.slide.now{display:flex}.in{position:relative;flex:1;min-height:0;width:100%;max-width:calc(1160*var(--u));margin:0 auto;padding:calc(30*var(--u)) calc(52*var(--u)) calc(14*var(--u));display:flex;flex-direction:column}\
h1,h2{font-family:var(--head);font-weight:var(--weight);margin:0;line-height:1.25;text-wrap:balance}h2{font-size:calc(31*var(--u)*var(--z))}h1{font-size:calc(46*var(--u)*var(--z))}\
.rule{flex:none;width:calc(46*var(--u));height:calc(4*var(--u));background:var(--accent);margin:0 0 calc(12*var(--u))}\
.cover .in,.opening .in{justify-content:center;padding-bottom:calc(70*var(--u))}.opening h2{font-size:calc(42*var(--u)*var(--z))}.sub{font-size:calc(21*var(--u)*var(--z));color:var(--soft);margin-top:calc(16*var(--u))}\
.body{flex:1;min-height:0;display:flex;gap:calc(28*var(--u));margin-top:calc(18*var(--u))}.body.under{flex-direction:column;gap:calc(14*var(--u))}\
.pts{flex:1;min-width:0;min-height:0;overflow-y:auto;font-size:calc(var(--s)*var(--u)*var(--z));line-height:1.38}.body.beside-pic .pts{flex:0 0 43%}.body.under .pts{flex:0 1 auto;max-height:62%}\
.p{position:relative;padding-left:1.05em}.p+.p{margin-top:.5em}.p.sub1{padding-left:2.1em;font-size:.88em}.p.sub1{margin-top:.25em!important}.p::before{content:'•';position:absolute;left:.1em;color:var(--accent)}.p.sub1::before{content:'–';left:1.1em;color:var(--soft)}\
figure{flex:1;min-width:0;min-height:0;margin:0;display:flex;flex-direction:column;align-items:center;gap:calc(8*var(--u))}.frame{flex:1;min-height:0;width:100%;display:flex;align-items:center;justify-content:center}.frame a,.frame span{display:block;line-height:0}.frame img{display:block;max-width:100%}\
figcaption{flex:none;max-width:100%;font-size:calc(14*var(--u)*var(--z));line-height:1.4;color:var(--soft);display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:3;overflow:hidden}\
.foot{flex:none;font-size:calc(12.5*var(--u)*var(--z));color:var(--soft);padding-top:calc(10*var(--u));white-space:nowrap;overflow:hidden;text-overflow:ellipsis}\
a{color:inherit;text-decoration:none}a.said:hover{text-decoration:underline;text-decoration-color:var(--accent);text-decoration-thickness:2px;text-underline-offset:.18em}a.page{font-size:.55em;color:var(--accent);margin-left:.45em;vertical-align:.3em;white-space:nowrap}a.page:hover,a.from:hover{text-decoration:underline}\
a.pic:hover{outline:3px solid var(--accent);outline-offset:3px}body[data-look=dark] .frame img{background:#fff;border-radius:4px}\
.parts{display:none;flex:none;flex-wrap:wrap;gap:calc(5*var(--u));margin-bottom:calc(10*var(--u));max-height:calc(26*var(--u)*var(--z));overflow:hidden}body[data-look=lecture] .parts{display:flex}.parts button{font:calc(12.5*var(--u)*var(--z))/1.2 var(--sans);color:var(--soft);background:none;border:1px solid var(--line);border-radius:99px;padding:calc(4*var(--u)) calc(10*var(--u));cursor:pointer;white-space:nowrap}.parts button.on{background:var(--accent);border-color:var(--accent);color:#fff;font-weight:600}\
body[data-look=lecture] .content .rule{display:none}body[data-look=journal] .content .rule{display:none}body[data-look=journal] .content h2{padding-bottom:calc(9*var(--u));border-bottom:1px solid var(--line)}\
.notes{display:none;flex:none;max-height:26%;overflow-y:auto;padding:10px 24px;font-size:calc(17px*var(--z));line-height:1.6;white-space:pre-wrap;border-top:1px solid var(--line)}body.noted:not(.read) .slide.now .notes:not(:empty){display:block}.more,.lab{display:none}\
#all{position:fixed;inset:0;z-index:30;background:var(--paper);overflow-y:auto;padding:32px 24px}#all[hidden]{display:none}#all ol{max-width:720px;margin:0 auto;padding:0;list-style:none}#all button{display:flex;gap:14px;width:100%;text-align:left;font:16px/1.4 var(--sans);color:var(--ink);background:none;border:0;border-radius:6px;padding:8px 12px;cursor:pointer}#all button:hover,#all button.on{background:color-mix(in srgb,var(--accent) 14%,transparent)}#all .head{font-weight:700}#all i{font-style:normal;color:var(--soft);min-width:2em}\
body.read{height:auto;overflow:auto;--u:1px!important}body.read main{height:auto;padding-bottom:80px}body.read .slide,body.read .slide.now{display:block;height:auto;max-width:calc(780px + 40px);margin:0 auto;padding:34px 20px;border-bottom:1px solid var(--line);scroll-margin-top:38px}body.read .in{display:block;max-width:none;padding:0}\
body.read h1{font-size:calc(32px*var(--z))}body.read h2{font-size:calc(24px*var(--z))}body.read .opening h2{font-size:calc(29px*var(--z))}body.read .sub{font-size:calc(16px*var(--z))}body.read .body{display:block;margin-top:14px}body.read .pts{font-size:calc(17.5px*var(--z));line-height:1.65;max-height:none;overflow:visible}body.read figure{display:block;margin-top:18px}\
body.read .frame{display:block}body.read .frame a,body.read .frame span{display:inline-block;max-width:100%}body.read .frame img{width:auto!important;height:auto!important;max-width:100%;max-height:80vh}body.read figcaption{display:block;font-size:calc(14px*var(--z));margin-top:8px}body.read .foot{font-size:calc(13px*var(--z));white-space:normal}body.read .parts{display:none}\
body.read .notes:not(:empty){display:block;max-height:none;border:0;padding:0;margin-top:14px;color:var(--ink);font-size:calc(16px*var(--z));line-height:1.75}body.read .more:not(:empty){display:block;margin-top:18px;padding:4px 18px 10px;border-left:3px solid var(--accent);background:color-mix(in srgb,var(--accent) 6%,transparent);font-size:calc(16px*var(--z));line-height:1.7;overflow-wrap:break-word}body.read .lab{display:block;font-size:calc(13px*var(--z));color:var(--accent);font-weight:600;margin-top:10px}\
.more a{color:var(--accent)}.more table{border-collapse:collapse}.more td,.more th{border:1px solid var(--line);padding:5px 9px;text-align:left}.more .table,.more pre{overflow-x:auto}\
@media(max-width:700px){header .b-notes,header .b-all{display:none}}@page{size:960px 540px;margin:0}body.read .b-notes,body.read .b-full{display:none}@media print{*{print-color-adjust:exact;-webkit-print-color-adjust:exact}body{height:auto!important;overflow:visible!important}header,#all,.notes{display:none!important}main{padding:0!important;height:auto!important}body:not(.read) .slide{display:flex!important;height:540px;break-after:page}}";

const SCRIPT: &str = "(function(){var b=document.body,R=document.documentElement,S=[].slice.call(document.querySelectorAll('.slide')),i=0,typed='',z=1,hd=document.querySelector('header'),all=document.getElementById('all'),q=function(s){return document.querySelector(s)};\
function reads(){return b.classList.contains('read')}\
function fit(s,W,H){var a=W/H,u=Math.min(W/(a<4/3?Math.max(620,960*Math.pow(a*.75,.6)):960),H/540);R.style.setProperty('--u',u+'px');var d=s.querySelector('.body');if(!d)return;var t=d.querySelector('.pts'),f=d.querySelector('.frame'),m=f&&f.querySelector('img'),r=m&&m.naturalWidth?m.naturalWidth/m.naturalHeight:1.5;\
s.style.setProperty('--z',1);if(m)m.style.width=m.style.height='0';\
function room(){return f?Math.min(f.clientWidth,f.clientHeight*r):0}\
function size(){for(var n=28;n>15;n--){s.style.setProperty('--s',n);if(t.scrollHeight<=t.clientHeight+1)return n}s.style.setProperty('--s',15);return t.scrollHeight<=t.clientHeight+1?15:14}\
if(t&&f){var best=0,mode='beside-pic',at=20;['beside-pic','under'].forEach(function(c){d.className='body '+c;var n=size(),w=room()*(n<18?n/22:1);if(w>best){best=w;mode=c;at=n}});d.className='body '+mode;s.style.setProperty('--s',Math.max(15,at))}else if(t)size();\
s.style.removeProperty('--z');if(m){var k=room();m.style.width=k+'px';m.style.height=k/r+'px'}}\
function refit(){if(reads())return;var s=S[i],n=b.classList.contains('noted')?s.querySelector('.notes').offsetHeight:0;fit(s,s.clientWidth,s.clientHeight-n)}\
function count(){q('.n').textContent=(i+1)+' / '+S.length}\
function show(n,still){i=Math.max(0,Math.min(S.length-1,n));S.forEach(function(s,k){s.classList.toggle('now',k===i)});count();if(!still&&!reads())try{history.replaceState(null,'','#'+(i+1))}catch(e){}if(reads()){if(!still)S[i].scrollIntoView()}else refit()}\
function go(d){if(b.classList.contains('beside'))pdfShut();show(i+d)}\
function read(on){b.classList.toggle('read',on);q('.b-read').classList.toggle('on',on);q('.b-read').textContent=q('.b-read').getAttribute(on?'data-back':'data-go');if(on){try{history.replaceState(null,'','#read')}catch(e){}if(document.fullscreenElement)document.exitFullscreen();S[i].scrollIntoView()}else show(i)}\
function zoom(n){z=Math.max(.6,Math.min(2,Math.round(n*10)/10));R.style.setProperty('--z',z);try{localStorage.setItem('wisp-slides-size',z)}catch(e){}refit()}\
function over(){var ol=all.querySelector('ol');ol.textContent='';S.forEach(function(s,k){var l=document.createElement('li'),c=document.createElement('button'),n=document.createElement('i');n.textContent=k+1;c.appendChild(n);c.appendChild(document.createTextNode(s.getAttribute('data-title')));c.className=(s.classList.contains('content')?'':'head ')+(k===i?'on':'');c.onclick=function(){all.hidden=true;show(k)};l.appendChild(c);ol.appendChild(l)});all.hidden=false;all.querySelector('.on').focus()}\
function full(){if(document.fullscreenElement)document.exitFullscreen();else if(R.requestFullscreen)R.requestFullscreen()}\
q('.b-all').onclick=over;q('.b-notes').onclick=function(){this.classList.toggle('on',b.classList.toggle('noted'));refit()};q('.b-read').onclick=function(){read(!reads())};q('.b-full').onclick=full;\
q('.b-less').onclick=function(){zoom(z-.1)};q('.b-large').onclick=function(){zoom(z+.1)};q('.b-same').onclick=function(){zoom(1)};\
q('.b-look').onchange=function(){b.setAttribute('data-look',this.value);this.blur();refit()};\
document.querySelectorAll('.parts button').forEach(function(p){p.onclick=function(){show(+p.getAttribute('data-to'))}});\
addEventListener('resize',refit);addEventListener('load',refit);addEventListener('pdf',refit);document.addEventListener('fullscreenchange',refit);document.addEventListener('mousemove',function(e){hd.classList.toggle('near',e.clientY<44)});\
addEventListener('scroll',function(){if(!reads())return;for(var k=S.length-1;k>0&&S[k].getBoundingClientRect().top>innerHeight/3;k--);if(k!==i){i=k;count()}},{passive:true});\
addEventListener('beforeprint',function(){if(reads())return;S.forEach(function(s){s.style.cssText='display:flex;width:960px;height:540px';fit(s,960,540)})});addEventListener('afterprint',function(){S.forEach(function(s){s.style.cssText=''});show(i,true)});\
document.addEventListener('keydown',function(e){if(e.metaKey||e.ctrlKey||e.altKey||/^(SELECT|INPUT)$/.test(e.target.tagName))return;var k=e.key,on=e.target.closest&&e.target.closest('button,a');\
if(!all.hidden){if(k==='Escape'||k==='g'||k==='G'){all.hidden=true;e.preventDefault()}else if(k==='ArrowDown'||k==='ArrowUp'){var c=[].slice.call(all.querySelectorAll('button')),at=c.indexOf(document.activeElement)+(k==='ArrowDown'?1:-1);c[(at+c.length)%c.length].focus();e.preventDefault()}return}\
if(/^[0-9]$/.test(k)){typed+=k;return}if(k==='Enter'&&typed){show(typed-1);typed='';e.preventDefault();return}typed='';if(on&&(k===' '||k==='Enter'))return;\
if(k==='+'||k==='='){zoom(z+.1);e.preventDefault();return}if(k==='-'){zoom(z-.1);e.preventDefault();return}\
if(reads()&&(k===' '||/^(Page|Home|End|ArrowUp|ArrowDown)/.test(k)))return;\
if(k==='ArrowRight'||k==='ArrowDown'||k==='PageDown'||k===' '){go(1)}else if(k==='ArrowLeft'||k==='ArrowUp'||k==='PageUp'){go(-1)}else if(k==='Home'){show(0)}else if(k==='End'){show(S.length-1)}else if(k==='g'||k==='G'){over()}else if(k==='n'||k==='N'){q('.b-notes').click()}else if(k==='f'||k==='F'){full()}else return;e.preventDefault()});\
q('main').addEventListener('click',function(e){if(reads()||e.target.closest('a,button,.notes')||String(getSelection()))return;if(b.classList.contains('beside')){pdfShut();return}go(1)});\
var x=null,y=0;q('main').addEventListener('touchstart',function(e){x=e.touches.length===1?e.touches[0].clientX:null;y=e.touches[0].clientY},{passive:true});q('main').addEventListener('touchend',function(e){if(x===null||reads())return;var t=e.changedTouches[0],dx=t.clientX-x;x=null;if(Math.abs(dx)>50&&Math.abs(dx)>2*Math.abs(t.clientY-y))go(dx<0?1:-1)});\
try{z=parseFloat(localStorage.getItem('wisp-slides-size'))||1}catch(e){}R.style.setProperty('--z',z);\
show((parseInt(location.hash.slice(1),10)||1)-1,true);if(location.hash==='#read'||innerWidth<700)read(true)})();";

fn point(point: &Point, html: &mut Html) -> String {
    let words = html.line(&point.text);
    let words = match point.leads.first() {
        Some(lead) => link(&lead.href, &words, "said", &lead.what, &lead.quote),
        None => words,
    };
    let pages: String = point.leads.iter().map(|lead| link(&lead.href, &escape(&lead.page), "page", &lead.what, &lead.quote)).collect();
    format!("<div class=\"p{}\">{words}{pages}</div>", if point.level == 0 { "" } else { " sub1" })
}

/// What stands under a slide, and its end.
fn after(notes: &str, more: &str, en: bool) -> String {
    let more = if more.is_empty() { String::new() } else { format!("<div class=\"more\"><div class=\"lab\">{}</div>{more}</div>", if en { "Further reading" } else { "拓展内容" }) };
    format!("<div class=\"notes\">{}</div>{more}</section>", escape(notes))
}

/// The deck as a page of its own, in the look `look` (a key of `LOOKS`). `html` is what the slides' `more` was written with.
pub fn page(deck: &Deck, look: &str, html: &mut Html) -> String {
    let w = |zh: &'static str, english: &'static str| if deck.en { english } else { zh };
    let plain = |text: &str| escape(&markdown::inline(text).text);
    // The parts of the talk, by the place of their slides; the title page is the first.
    let parts: Vec<(usize, &str)> = deck.slides.iter().enumerate().filter(|(_, slide)| slide.opens()).map(|(n, slide)| (n + 1, slide.title.as_str())).collect();
    let mut main = format!("<section class=\"slide cover\" data-title=\"{}\"><div class=\"in\"><div class=\"rule\"></div><h1>{}</h1>", plain(&deck.title), html.line(&deck.title));
    if !deck.subtitle.is_empty() { main.push_str(&format!("<div class=\"sub\">{}</div>", html.line(&deck.subtitle))) }
    main.push_str("</div>");
    main.push_str(&after(&deck.notes, &deck.more, deck.en));
    for (n, slide) in deck.slides.iter().enumerate() {
        main.push_str(&format!("<section class=\"slide {}\" data-title=\"{}\"><div class=\"in\">", if slide.opens() { "opening" } else { "content" }, plain(&slide.title)));
        if parts.len() > 1 && !slide.opens() {
            let here = parts.iter().rposition(|(at, _)| *at < n + 1);
            main.push_str("<div class=\"parts\">");
            for (p, (to, name)) in parts.iter().enumerate() { main.push_str(&format!("<button type=\"button\" data-to=\"{to}\"{}>{}</button>", if here == Some(p) { " class=\"on\"" } else { "" }, plain(name))) }
            main.push_str("</div>");
        }
        main.push_str("<div class=\"rule\"></div>");
        if !slide.title.is_empty() { main.push_str(&format!("<h2>{}</h2>", html.line(&slide.title))) }
        if !slide.opens() {
            main.push_str(&format!("<div class=\"body{}\">", if slide.points.is_empty() || slide.picture.is_none() { "" } else { " beside-pic" }));
            if !slide.points.is_empty() {
                main.push_str("<div class=\"pts\">");
                for one in &slide.points { main.push_str(&point(one, html)) }
                main.push_str("</div>");
            }
            if let Some((picture, lead)) = &slide.picture {
                let shown = format!("<img alt=\"{}\" src=\"data:image/{};base64,{}\">", plain(&slide.caption), if picture.kind == "jpg" { "jpeg" } else { picture.kind }, ai::base64(&picture.bytes));
                let shown = match lead { Some(lead) => link(&lead.href, &shown, "pic", &lead.what, ""), None => format!("<span>{shown}</span>") };
                main.push_str(&format!("<figure><div class=\"frame\">{shown}</div>"));
                if !slide.caption.is_empty() { main.push_str(&format!("<figcaption>{}</figcaption>", html.line(&slide.caption))) }
                main.push_str("</figure>");
            }
            main.push_str("</div>");
            if !slide.source.is_empty() {
                let words = html.line(&slide.source);
                let words = match &slide.source_lead { Some(lead) => link(&lead.href, &words, "from", &lead.what, ""), None => words };
                main.push_str(&format!("<div class=\"foot\">{words}</div>"));
            }
        }
        main.push_str("</div>");
        main.push_str(&after(&slide.notes, &slide.more, deck.en));
    }
    let looks: String = LOOKS.iter().map(|(key, zh, english)| format!("<option value=\"{key}\"{}>{}</option>", if *key == look { " selected" } else { "" }, w(zh, english))).collect();
    let button = |class: &str, title: &str, words: &str| format!("<button type=\"button\" class=\"{class}\" title=\"{title}\">{words}</button>");
    let (after, back) = (w("课后模式", "Read"), w("回到放映", "Present"));
    let bar = [
        format!("<header><span class=\"n\"></span><select class=\"b-look\" title=\"{}\">{looks}</select>", w("模板", "Template")),
        button("b-less", w("缩小字号（-）", "Smaller text (-)"), "A−"), button("b-same", w("恢复字号", "Reset the text size"), "A"), button("b-large", w("放大字号（+）", "Larger text (+)"), "A+"),
        button("b-all", w("总览（G）", "Overview (G)"), w("总览", "Overview")), button("b-notes", w("讲稿（N）", "Notes (N)"), w("讲稿", "Notes")),
        format!("<button type=\"button\" class=\"b-read\" title=\"{}\" data-go=\"{after}\" data-back=\"{back}\">{after}</button>", w("所有页连成一页往下滚，带讲稿和拓展内容", "All slides on one page to scroll, with the notes and further reading")),
        button("b-full", w("全屏（F）", "Full screen (F)"), w("全屏", "Full screen")), "</header>".into(),
    ].concat();
    format!(
        "<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{STYLE}{PANEL_STYLE}</style></head><body data-look=\"{look}\">{bar}<main>{main}</main><div id=\"all\" hidden><ol></ol></div>{}<script>{PANEL_SCRIPT}</script><script>{SCRIPT}</script></body></html>",
        if deck.en { "en" } else { "zh" }, plain(&deck.title), panel(deck.en)
    )
}
