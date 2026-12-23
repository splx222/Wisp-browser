//! The scripts Wisp runs in a page: reading scroll and typed text and putting them back, the strip
//! that moves the window, and sign-in forms.
//! `ExecuteScript` works even when page scripts are off, so Lite mode is covered too.

use super::PageState;

/// Returns a `PageState`. Passwords, hidden and file fields, card fields and one-time codes are
/// skipped here, inside the page, so they never reach Wisp at all.
pub const CAPTURE: &str = r##"(()=>{
const one=s=>{try{return document.querySelectorAll(s).length===1}catch(e){return false}};
const key=e=>{
  let s='#'+CSS.escape(e.id);
  if(e.id&&one(s))return s;
  s=e.tagName.toLowerCase()+'[name="'+CSS.escape(e.name||'')+'"]';
  if(e.name&&one(s))return s;
  const p=[];
  for(let n=e;n.parentElement;n=n.parentElement)
    p.unshift(n.tagName.toLowerCase()+':nth-child('+([...n.parentElement.children].indexOf(n)+1)+')');
  return ':root>'+p.join('>');
};
const skipType=/^(password|hidden|file|submit|button|image|reset)$/;
const secret=/passw|passcode|pwd|cvv|cvc|card.?(no|num)|security.?code|one.?time|\botp\b/i;
const f=[];
for(const e of document.querySelectorAll('input,textarea,select')){
  if(f.length>=300)break;
  if(skipType.test(e.type))continue;
  const ac=(e.getAttribute('autocomplete')||'').toLowerCase().split(/\s+/);
  if(ac.some(a=>a.startsWith('cc-')||a==='one-time-code'||a.endsWith('-password')))continue;
  if(secret.test((e.name||'')+' '+(e.id||'')))continue;
  if(e.type==='checkbox'||e.type==='radio'){
    if(e.checked!==e.defaultChecked)f.push({k:key(e),v:'',c:e.checked});
  }else if(e.tagName==='SELECT'){
    if([...e.options].some(o=>o.selected!==o.defaultSelected))f.push({k:key(e),v:e.value});
  }else if(e.value!==e.defaultValue&&e.value.length<200000)f.push({k:key(e),v:e.value});
}
return{x:scrollX,y:scrollY,fields:f};
})()"##;

/// Refills the fields, then scrolls. Returns the scroll position it reached.
pub fn restore(s: &PageState) -> String {
    let json = serde_json::to_string(s).unwrap_or_else(|_| "{}".into());
    format!(
        r#"(d=>{{
for(const f of d.fields||[]){{
  let e;try{{e=document.querySelector(f.k)}}catch(_){{}}
  if(!e||!/^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName)||/^(password|hidden|file)$/.test(e.type))continue;
  const isBox='c'in f,p=isBox?'checked':'value';
  const set=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e),p);
  if(set&&set.set)set.set.call(e,isBox?f.c:f.v);else e[p]=isBox?f.c:f.v;
  e.dispatchEvent(new Event('input',{{bubbles:true}}));
  e.dispatchEvent(new Event('change',{{bubbles:true}}));
}}
if(d.x||d.y)scrollTo({{left:d.x,top:d.y,behavior:'instant'}});
return scrollY;
}})({json})"#
    )
}

/// The second try for pages that grow late. Does nothing if the user has scrolled meanwhile.
pub fn retry_scroll(s: &PageState, reached: f64) -> String {
    format!(
        "(()=>{{if(Math.abs(scrollY-({reached}))<2&&Math.abs(scrollY-({y}))>2)scrollTo({{left:{x},top:{y},behavior:'instant'}});return scrollY}})()",
        x = s.x,
        y = s.y
    )
}

/// Chromium's autoplay rule leaves muted media alone, and news sites start it all the time. This
/// holds it to the same rule: nothing plays before the first click or key press on the page.
/// Media with sound is left to Chromium, which also knows about clicks passed on to frames.
pub const NO_MUTED_AUTOPLAY: &str = "(()=>{const P=HTMLMediaElement.prototype,p=P.play,\
q=m=>(m.muted||!m.volume)&&!navigator.userActivation?.hasBeenActive;\
P.play=function(){return q(this)?Promise.reject(new DOMException('play() needs a click first','NotAllowedError')):p.apply(this,arguments)};\
addEventListener('play',e=>{const m=e.target;if(m instanceof HTMLMediaElement&&q(m))m.pause()},true)})()";

/// Runs in every page, and only talks when there's something to say.
///
/// The strip: where the page goes up to the window's top edge, a press in its first `g` pixels that
/// turns into a drag moves the window. A plain click stays the page's own.
///
/// Sign-ins: says when a password field shows up, and what was typed when the form is sent. Card
/// fields and one-time codes are left out here, inside the page.
const PAGE: &str = r##"(()=>{
const W=window.chrome?.webview;if(!W||top!==self)return;
const send=W.postMessage.bind(W),on=(t,f,o=true)=>addEventListener(t,f,o);
let g=GRIP,over=false,t=null,x=0,y=0,from=0;
const tell=v=>{if(v!==over){over=v;send({k:'strip',on:v})}};
const inside=e=>g>0&&e.clientY*devicePixelRatio<g;
const own='input,textarea,select,[contenteditable=""],[contenteditable=true],[role=slider],[role=scrollbar],[role=textbox]';
const busy=n=>{for(;n;n=n.parentNode||n.host)if(n.matches?.(own))return true;return false};
chrome.webview.addEventListener('message',e=>{const n=e.data&&e.data.grip;if(typeof n==='number'){g=n;if(!g)tell(false)}});
on('mousedown',e=>{
  t=null;
  if(e.button||!inside(e)||busy(e.composedPath()[0])||e.clientX>=document.documentElement.clientWidth)return;
  t=e.composedPath()[0];x=e.screenX;y=e.screenY;from=e.clientY*devicePixelRatio;
});
on('mouseup',()=>{t=null});
for(const k of['dragstart','selectstart'])on(k,e=>{if(t)e.preventDefault()},{capture:true,passive:false});
on('mousemove',e=>{
  tell(inside(e));
  if(!t)return;
  if(!(e.buttons&1)){t=null;return}
  if(Math.abs(e.screenX-x)+Math.abs(e.screenY-y)<5)return;
  const n=t;t=null;tell(false);
  send({k:'drag',y:from});
  n.dispatchEvent(new MouseEvent('mouseup',{bubbles:true,composed:true}));
});
on('mouseout',e=>{if(!e.relatedTarget)tell(false)});
const secret=/cvv|cvc|card.?(no|num)|security.?code|one.?time|\botp\b/i,seen=new Set,told=new WeakSet;
const vis=e=>e.isConnected&&!e.disabled&&e.getClientRects().length>0;
const all=()=>{
  for(const e of document.querySelectorAll('input[type=password]')){
    const a=(e.getAttribute('autocomplete')||'').toLowerCase();
    if(!/cc-|one-time/.test(a)&&!secret.test(e.name+' '+e.id))seen.add(e);
  }
  for(const e of seen)if(!e.isConnected)seen.delete(e);
  return[...seen].filter(vis);
};
let last='',said='';
const look=()=>{let n=0;for(const p of all())if(!told.has(p)){told.add(p);n++}if(n)send({k:'form'})};
const take=()=>{
  const p=all().filter(e=>e.value);if(!p.length)return;
  const m=p.length,w=(m>1&&p[m-1].value===p[m-2].value?p[m-1]:p[0]).value;
  const n=[...(p[0].form||document).querySelectorAll('input')].filter(e=>/^(text|email|tel)$/.test(e.type)&&!seen.has(e)&&vis(e)&&e.value&&(e.compareDocumentPosition(p[0])&4)).pop();
  const u=(n?n.value:last).trim(),s=u+'\n'+w;
  if(s!==said&&w.length<500&&u.length<500){said=s;send({k:'login',u,p:w})}
};
on('change',e=>{const i=e.target;if(i?.type==='email'||/user/.test(i?.autocomplete||''))last=i.value});
on('submit',take);
on('keydown',e=>{if(e.key==='Enter'&&seen.has(e.target))take()});
on('click',e=>{
  const b=e.composedPath().find(n=>n.matches?.('button,input[type=submit],[role=button]'));
  if(b&&seen.size&&(b.type==='submit'||(b.textContent||'').trim().length>1)&&all().some(p=>p.value&&(!p.form||p.form.contains(b)&&b.type==='submit')))take();
});
on('focusin',e=>{if(e.target.tagName==='INPUT')look()});
document.addEventListener('DOMContentLoaded',look);
on('load',()=>{look();setTimeout(look,1500)});
})()"##;

/// `PAGE` with the number of pixels at the top that move the window; 0 for none. A page that's
/// already there is told with a message, but only when it changes: to the engine a message or a
/// script from outside counts as a click of the user's, and media would start by itself.
pub fn page(grip: i32) -> String {
    PAGE.replacen("GRIP", &grip.to_string(), 1)
}

/// Fills in a sign-in, if the page is still on that host and nothing was typed there. `force`
/// replaces what's in the fields, for when the user picked an account. Not for forms with two
/// password fields, which make a new password.
pub fn fill(site: &str, user: &str, password: &str, force: bool) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_default();
    format!(
        r#"((h,u,w,f)=>{{
if(location.hostname.replace(/^www\./,'')!==h)return;
const vis=e=>!e.disabled&&!e.readOnly&&e.getClientRects().length>0;
const P=[...document.querySelectorAll('input[type=password]')].filter(vis),p=P[0];
if(P.length!==1||p.value&&!f||/new-password|cc-|one-time/.test(p.autocomplete))return;
const n=[...(p.form||document).querySelectorAll('input')].filter(e=>/^(text|email|tel)$/.test(e.type)&&vis(e)&&(e.compareDocumentPosition(p)&4)).pop();
if(n&&n.value&&n.value!==u&&!f)return;
const put=(e,v)=>{{
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(e,v);
  for(const k of['input','change'])e.dispatchEvent(new Event(k,{{bubbles:true}}));
}};
if(n&&u)put(n,u);
put(p,w);
}})({},{},{},{force})"#,
        q(site),
        q(user),
        q(password)
    )
}

/// Reads the page's session storage: `[origin, {key: value}]`, or null if there's nothing or far
/// too much. A WebView starts with an empty one, and some sites keep the sign-in of a tab there.
pub const SESSION_STORAGE: &str = "(()=>{try{const s=sessionStorage;if(!s.length)return null;const o={};let n=0;\
for(let i=0;i<s.length;i++){const k=s.key(i);o[k]=s.getItem(k);n+=k.length+o[k].length}return n<1e6?[origin,o]:null}catch(e){return null}})()";

/// Puts it back before the page's own scripts run.
pub fn session_storage(json: &str) -> String {
    format!("(d=>{{try{{if(top===self&&d&&origin===d[0]&&!sessionStorage.length)for(const k in d[1])sessionStorage.setItem(k,d[1][k])}}catch(e){{}}}})({json})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ghost::Field;

    #[test]
    fn page_text_cannot_break_out_of_the_restore_script() {
        let s = PageState {
            fields: vec![Field { key: "#a".into(), value: "\"});alert(1);({\"".into(), checked: None }],
            ..Default::default()
        };
        assert!(restore(&s).contains(r#"\"});alert(1);({\""#));
    }

    #[test]
    fn passwords_cannot_break_out_of_the_fill_script() {
        let s = fill("a.com", "me", "\"),alert(1),(\"", false);
        assert!(s.contains(r#""\"),alert(1),(\"""#) && s.contains("replace(/^www\\./"));
    }

    #[test]
    fn capture_output_parses() {
        let s: PageState = serde_json::from_str(r##"{"x":0,"y":99.5,"fields":[{"k":"#a","v":"","c":true}]}"##).unwrap();
        assert_eq!((s.y, s.fields[0].checked), (99.5, Some(true)));
    }

    #[test]
    fn capture_names_every_secret_kind() {
        for word in ["password", "hidden", "file", "cc-", "one-time-code"] {
            assert!(CAPTURE.contains(word), "{word}");
        }
    }
}
