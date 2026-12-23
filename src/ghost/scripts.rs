//! The two scripts Wisp runs in a page: one reads scroll and typed text, one puts them back.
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
