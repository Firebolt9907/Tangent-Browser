package com.firebolt9907.tangentbrowser.ui.content

import java.util.Locale
import mozilla.components.concept.engine.EngineSession

/**
 * Inject a top spacer `<div>` and a `scroll-padding-top` style so page content sits inside
 * the status-bar / SafariBar top safe area. When `skipHeaderInsets = false`, also walks
 * top-level `position: fixed/sticky` headers pinned near the top and moves their visible
 * content into the safe area, re-running on a MutationObserver. Pass `true` when the
 * EngineView itself is padded (per-site top-padding-fix) to avoid a restyle loop.
 *
 * [bottomPx] appends an end-of-document spacer `<div>` sized to the bottom pill / SafariBar so
 * ordinary in-flow content at the very bottom of the page (a footer link, a "forgot password"
 * button) gains enough scroll room to be brought clear of the pill and tapped. Unlike the top
 * inset this does NOT push content up: the pill stays a translucent overlay the page still scrolls
 * under; the spacer only lengthens the scrollable document by the pill's height. Pass 0 to skip it
 * (e.g. video fullscreen, where there is no bottom chrome).
 */
internal fun EngineSession.injectViewportSpacers(
    topPx: Int,
    bottomPx: Int = 0,
    skipHeaderInsets: Boolean = false,
) {
    loadJavascriptUrl(buildViewportSpacerScript(topPx, skipHeaderInsets))
    if (bottomPx > 0) loadJavascriptUrl(buildBottomSpacerScript(bottomPx))
}

/**
 * Builds the end-of-document bottom-spacer `javascript:` URL as a plain flattened string (JVM-unit
 * testable; pure). Appends a fixed-height spacer `<div>` as the last child of `<body>` and sets
 * `scroll-padding-bottom` so `scrollIntoView` for a bottom control also clears the pill. The spacer
 * self-heals: SPAs that rebuild `<body>` (or append their own trailing nodes) can drop or bury it,
 * so a bounded MutationObserver re-appends / re-floats it to the end. Use only `/* */` comments —
 * the script is flattened to one line, so a `//` would comment out the rest.
 */
internal fun buildBottomSpacerScript(bottomPx: Int): String {
    return """
        javascript:(()=> {
        const bottomPx=${bottomPx};
        const bottom=bottomPx+'px';
        const spacerId='tangent-bottom-scroll-spacer';
        const styleId='tangent-viewport-bottom-style';
        /* Writing textContent REPLACES the style element's text node, which is a childList
           mutation — and the observer below only recognised the spacer div as "ours", so every
           apply() re-triggered the observer, which scheduled another apply(). That ran this whole
           script at animation-frame rate (~120x/second) on every page, forever, for no visual
           change at all. Write only when the value actually differs, and mark the style element
           tangentIgnoreSafeTop so the TOP spacer's walk skips it too. */
        function ensureStyle(){let s=document.getElementById(styleId);if(!s){s=document.createElement('style');s.id=styleId;s.dataset.tangentIgnoreSafeTop='true';(document.head||document.documentElement).appendChild(s)}if(s.dataset.tangentIgnoreSafeTop!=='true')s.dataset.tangentIgnoreSafeTop='true';const t='html,body{scroll-padding-bottom:'+bottom+'!important;}';if(s.textContent!==t)s.textContent=t}
        function opaque(c){if(!c)return false;c=c.replace(/\s+/g,'');if(c==='transparent')return false;var m=c.match(/^rgba?\(([^)]+)\)${'$'}/i);if(m){var p=m[1].split(',');if(p.length>=4&&parseFloat(p[3])===0)return false}return true}
        /* Match the strip to the page: sample the element the spacer sits below, walking up its
           ancestors to the first real (opaque) background, then fall back to the body / html base
           color. Makes the reserved band read as a seamless continuation of the page instead of a
           transparent gap under a colored footer. */
        function bgColor(el){for(var n=el?el.previousElementSibling:null;n;n=n.parentElement){try{var c=getComputedStyle(n).backgroundColor;if(opaque(c))return c}catch(e){}}try{var b=getComputedStyle(document.body).backgroundColor;if(opaque(b))return b}catch(e){}try{var h=getComputedStyle(document.documentElement).backgroundColor;if(opaque(h))return h}catch(e){}return ''}
        function ensureSpacer(){
            const host=document.body;
            if(!host)return;
            let el=document.getElementById(spacerId);
            if(!el){el=document.createElement('div');el.id=spacerId}
            if(el.getAttribute('aria-hidden')!=='true')el.setAttribute('aria-hidden','true');
            if(el.dataset.tangentIgnoreSafeTop!=='true')el.dataset.tangentIgnoreSafeTop='true';
            if(host.lastElementChild!==el){host.appendChild(el)}
            const bg=bgColor(el);
            const css='height:'+bottom+'!important;min-height:'+bottom+'!important;width:100%!important;flex:0 0 auto!important;pointer-events:none!important;margin:0!important;padding:0!important;border:0!important;background:'+(bg||'transparent')+'!important;';
            /* CSSOM serializes cssText differently from the input shorthand and spacing. */
            if(el.__tangentBottomCss!==css||el.style.cssText!==el.__tangentAppliedBottomCss){
                el.style.cssText=css;
                el.__tangentBottomCss=css;
                el.__tangentAppliedBottomCss=el.style.cssText;
            }
        }
        function apply(){
            const observer=window.__tangentBottomObserver;
            observer.disconnect();
            ensureStyle();
            ensureSpacer();
            /* Only mutations that can displace the trailing spacer or its style need a repair.
               Rebind after body/head replacement so later direct-child mutations still work. */
            observer.observe(document,{childList:true});
            [document.documentElement,document.head,document.body,document.getElementById(styleId)]
                .forEach(function(node){if(node)observer.observe(node,{childList:true})});
        }
        function schedule(){
            if(window.__tangentBottomPending)return;
            window.__tangentBottomPending=true;
            requestAnimationFrame(function(){window.__tangentBottomPending=false;window.__tangentApplyBottomSpacer()});
        }
        if(!window.__tangentBottomObserver)window.__tangentBottomObserver=new MutationObserver(schedule);
        window.__tangentApplyBottomSpacer=apply;
        apply();
        setTimeout(schedule,1000);setTimeout(schedule,3000);
        if(!window.__tangentBottomListenersBound){window.__tangentBottomListenersBound=true;window.addEventListener('load',function(){schedule()},{passive:true});var wrapHist=function(n){var o=history[n];if(typeof o==='function'&&!o.__tangentBottomWrapped){var w=function(){var r=o.apply(this,arguments);schedule();setTimeout(schedule,300);return r};w.__tangentBottomWrapped=true;try{history[n]=w}catch(e){}}};wrapHist('pushState');wrapHist('replaceState');window.addEventListener('popstate',function(){schedule();setTimeout(schedule,300)});}
        })()
    """.trimIndent().replace("\n", "")
}

/**
 * Builds the injected top-viewport-spacer `javascript:` URL as a plain string, so the
 * hard-won robustness invariants (see [injectViewportSpacers]) can be pinned by JVM unit
 * tests without a device. Pure — no [EngineSession] receiver, no side effects.
 */
internal fun buildViewportSpacerScript(topPx: Int, skipHeaderInsets: Boolean): String {
    return """
        javascript:(()=> {
        const topPx=${topPx};
        const skipHeader=${if (skipHeaderInsets) "true" else "false"};
        /* Flow content only needs a compact visual offset. Keep topPx for pinned headers and
           anchor clearance, where controls must stay below the actual status bar. */
        const flowTopPx=Math.round(topPx*0.6);
        const top=flowTopPx+'px';
        const topId='tangent-top-scroll-spacer';
        const styleId='tangent-viewport-scroll-style';
        /* topPx is not a constant: ContentHost re-injects when the SafariBar collapses or expands,
           and rotation changes the status-bar height outright. The cooldown state, the rAF pending
           flag and the trailing timer all live on `window`, but applyHeaderInsets is a CLOSURE with
           topPx baked in — so a re-injection carrying a NEW inset was suppressed by the previous
           injection's cooldown, and the stale closure's pending timer then re-applied the OLD
           value. Going 48 -> 100 -> 48 left the header padded 100 and scroll-padding-top latched at
           the taller inset. Clear that state when the inset actually CHANGES; leaving it alone for
           a same-topPx re-inject keeps the deliberate rapid-re-inject no-op below. */
        if(window.__tangentTopPx!==topPx){window.__tangentSptApplied=0;window.__tangentTopPx=topPx;window.__tangentLastHeaderInsetMs=0;window.__tangentHeaderScanWaitingSince=0;window.__tangentHeaderInsetPending=false;if(window.__tangentTrailingTimer){clearTimeout(window.__tangentTrailingTimer);window.__tangentTrailingTimer=0}}
        function setSPT(v){let s=document.getElementById(styleId);if(!s){s=document.createElement('style');s.id=styleId;(document.head||document.documentElement).appendChild(s)}var vs=v+'px';s.textContent='html,body{scroll-padding-top:'+vs+'!important;}';try{if(document.documentElement)document.documentElement.style.setProperty('scroll-padding-top',vs,'important')}catch(e){}try{if(document.body)document.body.style.setProperty('scroll-padding-top',vs,'important')}catch(e){}}
        function ensureStyle(){let s=document.getElementById(styleId);if(!s){s=document.createElement('style');s.id=styleId;(document.head||document.documentElement).appendChild(s)}var de=document.documentElement;var base=0;try{de.style.removeProperty('scroll-padding-top');s.textContent='';base=px(getComputedStyle(de).scrollPaddingTop)}catch(e){}var floor=(base>0?base:0)+topPx;window.__tangentSptFloor=floor;var eff=Math.max(floor,window.__tangentSptApplied||0);var effS=eff+'px';window.__tangentSptEffPx=eff;s.textContent='html,body{scroll-padding-top:'+effS+'!important;}';try{if(de)de.style.setProperty('scroll-padding-top',effS,'important')}catch(e){}try{if(document.body)document.body.style.setProperty('scroll-padding-top',effS,'important')}catch(e){}}
        ensureStyle();
        function px(value){const n=parseFloat(value);return Number.isFinite(n)?n:0}
        /* Fill the reserved top strip with the color painted just BELOW it (the header / first content
           the spacer pushed down), Safari-style, so a colored nav bar reads as continuous up to the
           screen top instead of leaving a transparent gap above it. Sample the element at the strip's
           bottom edge and walk up to its first opaque background, falling back to body / html base.
           Fixed/sticky headers already fill the strip via applyFixed padding / applySticky box-shadow;
           this covers the in-flow (static) header case the spacer merely pushes down. */
        function topOpaque(c){if(!c)return false;c=c.replace(/\s+/g,'');if(c==='transparent')return false;var m=c.match(/^rgba?\(([^)]+)\)${'$'}/i);if(m){var p=m[1].split(',');if(p.length>=4&&parseFloat(p[3])===0)return false}return true}
        /* Read one element's paintable background: a gradient image (the common branded-header case,
           whose backgroundColor is often transparent) OR a solid opaque color. Returns null when the
           element paints nothing, so the walk continues to the next ancestor / the page base. Raster
           background-images are intentionally NOT carried up (a photo slice above the header looks
           worse than matching the base color). */
        /* A gradient every one of whose stops is near-transparent is an OVERLAY (a scrim, a fade,
           github's rgba(255,255,255,0 -> 0.1) sheen), not the bar's own fill. Copying it onto the
           strip paints nothing and hides the real background further down the stack. */
        function gradHasOpaque(img){try{var m=img.match(/rgba?\([^)]*\)/g);if(!m)return true;for(var i=0;i<m.length;i++){if(m[i].indexOf('rgba')!==0)return true;var p=m[i].slice(5,-1).split(',');if(parseFloat(p[3])>=0.85)return true}return false}catch(e){return true}}
        /* The strip sits ABOVE the element we sampled, so a vertical gradient must not be copied
           into it — that squashes the whole ramp into topPx and paints a colour from the MIDDLE of
           the bar (github: #000124 against a #030542 bar). Continued upward past its first stop a
           gradient clamps, so the honest fill is that stop's flat colour. Horizontal gradients are
           uniform vertically, so those are still copied verbatim. */
        function gradSplit(s){return s.split(/,(?![^(]*\))/)}
        function gradFlat(img){try{var t=img.trim();if(!/^linear-gradient\(/i.test(t))return '';var inner=t.replace(/^linear-gradient\(/i,'');inner=inner.slice(0,inner.lastIndexOf(')'));var parts=gradSplit(inner);var head=parts[0].trim();var hasDir=/^(to\s|[-0-9.]+(deg|turn|rad))/i.test(head);var toTop=false;if(hasDir){if(/to\s+(left|right)/i.test(head)&&!/top|bottom/i.test(head))return '';if(/deg/i.test(head)){var d=((parseFloat(head)%360)+360)%360;if(Math.abs(d-90)<20||Math.abs(d-270)<20)return '';toTop=(d<45||d>315)}else toTop=/to\s+top/i.test(head);parts.shift()}if(!parts.length)return '';var pick=(toTop?parts[parts.length-1]:parts[0]).trim();var m=pick.match(/^(rgba?\([^)]*\)|#[0-9a-fA-F]{3,8}|[a-zA-Z]+)/);return m?m[1]:''}catch(e){return ''}}
        /* A raster photo sized to cover its box hides the element's background-color completely:
           that colour is only the fallback for when the photo fails to load, and is often nothing
           like it (drxbox.com: #44b244 under a dark textured green). Copying it paints a flat band
           the photo never shows, so such an element contributes no colour and the walk carries on
           to what surrounds it. Only `cover`: a TILED image is usually a translucent texture over
           a real colour (quora.com: a 100px noise tile over #91a2a8), and that colour is the right
           strip fill. */
        function rasterCovers(cs){var i=cs.backgroundImage;if(!i||i==='none'||!/url\(/i.test(i))return false;return /cover/i.test(cs.backgroundSize)}
        function topPick(n){try{var cs=getComputedStyle(n);if(cs.display==='none'||cs.visibility==='hidden'||cs.opacity==='0')return null;var img=cs.backgroundImage;var col=cs.backgroundColor;if(rasterCovers(cs)&&!/gradient/i.test(img))return null;if(img&&img!=='none'&&/gradient/i.test(img)&&gradHasOpaque(img)){var flat=gradFlat(img);if(flat&&topOpaque(flat))return {c:flat};return {img:img,c:topOpaque(col)?col:''}}if(topOpaque(col))return {c:col}}catch(e){}return null}
        /* Which colour should the reserved strip be? The one the user SEES directly below it — so
           read the paint STACK at that point, topmost first, not the ancestor chain of whatever
           element happens to hit-test there. On github the bar under the strip is a hero gradient on
           `section#hero`, while the hit-test lands on a transparent `header` whose ancestors run
           straight to `body` (#0d1117): the ancestor walk copies the page background and leaves a
           dark strip above a blue bar. The stack contains the ancestors too, so this strictly
           supersedes the old walk. (Third time this loop that elementFromPoint's single hit was the
           wrong question and elementsFromPoint was the right one.) */
        /* A consent sheet or modal scrim is what the reader actually sees, so the strip has to show
           the SAME composite. Two ways the naive "first background in the stack" answer was wrong:
           a half-transparent scrim (temu's rgba(0,0,0,.5)) was copied onto the strip verbatim, where
           it composites over a different backdrop than it does over the page; and a full-screen
           <iframe> consent sheet (spiegel's Sourcepoint modal) was walked straight THROUGH to the
           brand gradient behind it, painting a bright orange strip above a dark sheet. So: collect
           translucent layers, fold them onto the first opaque one, and stop at anything large we
           cannot see through. */
        function topRgb(c){var m=(c||'').replace(/\s+/g,'').match(/^rgba?\(([^)]+)\)${'$'}/i);if(!m)return null;var p=m[1].split(',');var a=p.length>=4?parseFloat(p[3]):1;if(!isFinite(a))a=1;return {r:parseFloat(p[0])||0,g:parseFloat(p[1])||0,b:parseFloat(p[2])||0,a:a}}
        function topOver(t,b){var a=t.a+b.a*(1-t.a);if(a<=0)return b;return {r:(t.r*t.a+b.r*b.a*(1-t.a))/a,g:(t.g*t.a+b.g*b.a*(1-t.a))/a,b:(t.b*t.a+b.b*b.a*(1-t.a))/a,a:a}}
        function topFold(layers,base){var out=base;for(var i=layers.length-1;i>=0;i--)out=topOver(layers[i],out);return 'rgb('+Math.round(out.r)+', '+Math.round(out.g)+', '+Math.round(out.b)+')'}
        /* A big replaced element paints pixels we cannot read (cross-origin iframe, video, canvas)
           and hides everything behind it. Small ones are logos/icons inside a bar, so they must NOT
           abort the walk. */
        /* A photo or video BACKDROP that already spans the strip's own area (linktr.ee profiles: a position:fixed, z-index:-1 cover photo + video behind the whole page) is painted under the in-flow spacer, so the honest fill is no fill at all: a transparent strip shows exactly the same pixels the backdrop shows a few px lower. Any flat colour (the backdrop's black fallback, html's base) is a band across the photo. Only reached after every surface stacked ABOVE it at the sample point has been skipped as transparent, so a solid bar under the strip still wins. It must also paint BELOW the spacer, i.e. sit in a negative-z-index positioned layer: quora.com has a transparent decorative PNG in an absolute layer at y=0 that paints OVER the strip, and making the strip transparent under it exposed body's dark base where the page's grey belongs. */function topBelowFlow(n){for(var a=n,i=0;a&&a!==document.body&&a!==document.documentElement&&i<12;a=a.parentElement,i++){var c=getComputedStyle(a);if(c.position!=='static'&&c.zIndex!=='auto')return parseInt(c.zIndex,10)<0}return false}function topUnderStrip(n,r,sp,y){try{var st=sp&&sp.getBoundingClientRect?sp.getBoundingClientRect().top:0;if(r.top>st+1||r.bottom<y||r.width<window.innerWidth*0.9)return false;if(!topBelowFlow(n))return false;if(topOccluder(n,r))return true;var i=getComputedStyle(n).backgroundImage;return !!i&&/url\(/i.test(i)}catch(e){return false}}/* The same backdrop built as a pseudo-element (carrd.co: body::before/::after, position:fixed, z-index:-1, an image + gradient). Pseudo-elements never appear in elementsFromPoint, so the stack walk cannot see them and falls through to body's own colour. Checked only once the stack has produced no opaque surface. */function topPseudoBackdrop(){try{var hs=[document.documentElement,document.body];for(var i=0;i<hs.length;i++){if(!hs[i])continue;for(var k=0;k<2;k++){var c=getComputedStyle(hs[i],k?'::after':'::before');if(!c||c.content==='none'||c.display==='none'||c.position!=='fixed'||!(parseInt(c.zIndex,10)<0))continue;var img=c.backgroundImage;if(!img||img==='none')continue;if(px(c.top)>1||px(c.height)<window.innerHeight*0.5||px(c.width)<window.innerWidth*0.9)continue;return {c:'transparent'}}}}catch(e){}return null}function topOccluder(n,r){var t=n.tagName;if(t!=='IFRAME'&&t!=='VIDEO'&&t!=='CANVAS'&&t!=='EMBED'&&t!=='OBJECT'&&t!=='IMG')return false;return r.width>=window.innerWidth*0.6&&r.height>=40}
        /* elementsFromPoint stops at a shadow HOST, so a header rendered inside a shadow root (paypal's #shadow-host-header) is invisible to the sample and the strip takes whatever is behind the host — its warm page background above a white nav. collect() already pierces shadow roots for the header walk; the colour sampling has to as well. Inner elements paint above their host, so they go first. */function topStack(x,y,root,depth){var out=[];var st=(root&&root.elementsFromPoint)?root.elementsFromPoint(x,y):[];for(var i=0;i<st.length&&i<16;i++){var n=st[i];if(!n)continue;if(depth<3&&n.shadowRoot){var inner=topStack(x,y,n.shadowRoot,depth+1);for(var j=0;j<inner.length;j++){if(inner[j]!==n)out.push(inner[j])}}out.push(n)}return out}function topBgAt(sp,y,base){try{var x=Math.floor(window.innerWidth/2);var st=document.elementsFromPoint?topStack(x,y,document,0):[document.elementFromPoint(x,y)];var layers=[];for(var i=0;i<st.length&&i<24;i++){var n=st[i];if(!n||n===sp||n===document.documentElement||n===document.body)continue;if(n.id===topId||(n.dataset&&n.dataset.tangentIgnoreSafeTop==='true'))continue;var rect=null;try{rect=n.getBoundingClientRect()}catch(e){}if(rect&&topUnderStrip(n,rect,sp,y))return {c:'transparent'};if(rect&&topOccluder(n,rect))return null;/* A thin sliver pinned at the strip's edge — a Material progress-bar track, a divider, a 4px accent — is not the surface the strip should match. Google's apps put one exactly at topPx, and sampling it painted the strip #1e1f20 above a #0e0e0e app background. Require a real surface. */if(rect&&rect.height<16)continue;var r=topPick(n);if(!r)continue;if(r.img)return r;var col=topRgb(r.c);if(!col)continue;if(col.a>=0.999)return {c:layers.length?topFold(layers,col):r.c};/* A TRANSLUCENT overlay that spans the strip as well as the point being sampled paints over BOTH, so it is common to the two: folding it in would apply the scrim twice and leave the strip darker than the page under it (temu). Skip it and keep looking for the content it is dimming, which is what the strip has to match. An OPAQUE full-screen layer is not skipped — it covers the strip itself, so its colour is exactly what shows there. */if(rect&&rect.top<=1&&rect.bottom>=topPx-1&&rect.height>topPx+4)continue;layers.push(col)}if(layers.length&&base)return {c:topFold(layers,base)}}catch(e){}return null}
        /* Sample a few depths, not just one. topPx+2 can land in a 1-3px seam between the strip and
           the bar (wikipedia's minerva header has one), where the only thing painting is the page
           background — which then became a white strip above a grey bar. body/html are skipped in
           the stack walk and used only as the final fallback, so "there is a bar" always beats
           "there is a page background behind the bar". */
        /* The paint stack is the primary answer, but it can come up empty: a page whose bar is built entirely from transparent wrappers over a transparent body (udemy) yields no opaque layer at any depth, and returning nothing leaves the strip transparent — the very defect this fill exists to prevent. Fall back to the old ancestor walk from the element below the strip before giving up. */function topBgAnc(sp,y){try{var x=Math.floor(window.innerWidth/2);for(var n=document.elementFromPoint(x,y);n&&n!==document.documentElement;n=n.parentElement){if(n===sp||n.id===topId||(n.dataset&&n.dataset.tangentIgnoreSafeTop==='true'))continue;var r=topPick(n);if(r)return r}}catch(e){}return null}function topBg(sp,yBase){var rb=topPick(document.body);var rh=topPick(document.documentElement);var base=topRgb((rb&&rb.c)||(rh&&rh.c)||'')||{r:255,g:255,b:255,a:1};var y=typeof yBase==='number'?yBase:topPx;var ys=[y+2,y+6,y+12];for(var i=0;i<ys.length;i++){var r=topBgAt(sp,ys[i],base);if(r)return r}var pb=topPseudoBackdrop();if(pb)return pb;for(var j=0;j<ys.length;j++){var a2=topBgAnc(sp,ys[j]);if(a2)return a2}if(rb)return rb;if(rh)return rh;return null}
        /* A viewport-height-locked app shell (height:100vh / 100dvh / 100% of a locked body) does NOT
           shrink when the in-flow spacer pushes it down: its bottom topPx pixels leave the screen,
           taking the bottom nav / player / composer with them. In a scroll-locked document
           (html or body overflow:hidden — the web-app-shell norm) that strip is unreachable forever.
           Detect that shape and pad the SHELL itself instead (border-box, so its outer height stays
           the viewport height): the shell's own content is inset below the status bar and nothing
           falls off the bottom. */
        function vpShell(host){try{if(topPx<=0)return null;var hs=getComputedStyle(document.documentElement);var bs=getComputedStyle(host);if(hs.overflowY!=='hidden'&&bs.overflowY!=='hidden')return null;var vh=window.innerHeight;/* Sticky re-match: on a phone the soft keyboard shrinks window.innerHeight but NOT the large viewport `vh` unit, so a shell that is still exactly 100vh tall stops matching h~=innerHeight and we would tear the inset back off (content jumps under the status bar mid-typing) and swap to the in-flow spacer, which re-introduces the bottom clipping. Keep a shell we already chose as long as it is still in flow, wide, at the top and AT LEAST viewport-tall. */var q=[],i;for(i=0;i<host.children.length&&i<20;i++)q.push(host.children[i]);var guard=0;while(q.length&&guard<60){var k=q.shift();guard++;if(!k||k.nodeType!==1)continue;if(k.id===topId||(k.dataset&&k.dataset.tangentIgnoreSafeTop==='true'))continue;var kcs=getComputedStyle(k);/* a display:contents wrapper has no box of its own (telegram's #auth-flow-root) — padding it would do nothing, so look through it at the real shell inside */if(kcs.display==='contents'){for(i=0;i<k.children.length&&i<20;i++)q.push(k.children[i]);continue}if(kcs.display==='none'||kcs.visibility==='hidden'||kcs.position==='fixed'||kcs.position==='absolute')continue;var r=k.getBoundingClientRect();if(r.width<window.innerWidth*0.8||r.top>topPx+2)continue;var inner=r.height-px(kcs.paddingTop)-px(kcs.paddingBottom)-px(kcs.borderTopWidth)-px(kcs.borderBottomWidth);if(Math.abs(r.height-vh)<=4||Math.abs(inner-vh)<=4)return k}/* Fallback re-match: the soft keyboard shrinks window.innerHeight but NOT the large-viewport `vh` unit, so a shell that is still exactly 100vh tall no longer matches h~=innerHeight. Without this we would tear the inset off mid-typing and swap back to the in-flow spacer, re-introducing the bottom clipping. Only a FALLBACK though — a fresh match always wins, so an SPA route that swaps in a new shell gets inset. */var prev=window.__tangentShellEl;if(prev&&prev.isConnected&&host.contains(prev)){var pcs=getComputedStyle(prev);if(pcs.display!=='none'&&pcs.visibility!=='hidden'&&pcs.position!=='fixed'&&pcs.position!=='absolute'){var pr=prev.getBoundingClientRect();if(pr.width>=window.innerWidth*0.8&&pr.top<=topPx+2&&pr.height>=vh-4)return prev}}}catch(e){}return null}
        function padShell(k){if(k.dataset.tangentShellPadSaved!=='true'){var kcs=getComputedStyle(k);k.dataset.tangentShellOrigPad=k.style.paddingTop||'';k.dataset.tangentShellOrigBox=k.style.boxSizing||'';k.dataset.tangentShellBasePad=px(kcs.paddingTop);k.dataset.tangentShellPadSaved='true'}/* if the shell is itself the page's scroll container (html/body are locked, so root scroll-padding-top never applies to it) it needs its own scroll-padding-top, or in-page anchor jumps land under the status bar */var scs=getComputedStyle(k);if(scs.overflowY==='auto'||scs.overflowY==='scroll'){if(k.dataset.tangentShellOrigSpt==null)k.dataset.tangentShellOrigSpt=k.style.scrollPaddingTop||'';k.style.setProperty('scroll-padding-top',(window.__tangentSptEffPx||topPx)+'px','important')}k.style.setProperty('box-sizing','border-box','important');var tgt=(px(k.dataset.tangentShellBasePad)+topPx)+'px';if(k.__tangentShellPad!==tgt){k.style.setProperty('padding-top',tgt,'important');k.__tangentShellPad=tgt}}
        /* Padding the outer shell fixes the shell, but a descendant that is ITSELF viewport-locked
           (`height:100vh` — vh always means the FULL viewport, nothing in the page can redefine it)
           is still 100vh tall inside the shell's now-shorter content box, so its bottom topPx
           pixels hang off the screen again (web.telegram.org nests two such layers). Cap those to
           the remaining height. Walk only the wide/tall spine from the shell, bounded, so this
           stays cheap on deep app DOMs. */
        function capEl(k){if(k.dataset.tangentShellCapSaved!=='true'){k.dataset.tangentShellOrigMaxH=k.style.maxHeight||'';k.dataset.tangentShellCapSaved='true';(window.__tangentShellCapped=window.__tangentShellCapped||[]).push(k)}k.style.setProperty('max-height','calc(100vh - '+topPx+'px)','important');k.style.setProperty('box-sizing','border-box','important')}
        function capNested(root){try{var vh=window.innerHeight;var stack=[root];var guard=0;while(stack.length&&guard<400){var el=stack.pop();var ch=el.children;for(var i=0;i<ch.length&&i<20&&guard<400;i++){var k=ch[i];guard++;if(k.nodeType!==1)continue;if(k.id===topId||(k.dataset&&k.dataset.tangentIgnoreSafeTop==='true'))continue;var kcs=getComputedStyle(k);if(kcs.display==='none'||kcs.visibility==='hidden'||kcs.position==='fixed')continue;var r=k.getBoundingClientRect();if(r.width<window.innerWidth*0.8||r.height<vh-topPx-4)continue;if(Math.abs(r.height-vh)<=4)capEl(k);stack.push(k)}}}catch(e){}}
        function uncapNested(){var list=window.__tangentShellCapped||[];list.forEach(function(k){try{if(k.dataset.tangentShellCapSaved!=='true')return;k.style.maxHeight=k.dataset.tangentShellOrigMaxH||'';k.dataset.tangentShellCapSaved='false'}catch(e){}});window.__tangentShellCapped=[]}
        function unpadShell(k){uncapNested();if(!k||!k.dataset||k.dataset.tangentShellPadSaved!=='true')return;k.style.paddingTop=k.dataset.tangentShellOrigPad||'';k.style.boxSizing=k.dataset.tangentShellOrigBox||'';if(k.dataset.tangentShellOrigSpt!=null){k.style.scrollPaddingTop=k.dataset.tangentShellOrigSpt;delete k.dataset.tangentShellOrigSpt}k.dataset.tangentShellPadSaved='false';k.__tangentShellPad=null}
        /* Full-bleed PHOTO surfaces. When the thing directly under the strip is a wide in-flow box
           painted by a raster image, no flat colour can match it, and the image itself is usually
           cross-origin so its pixels cannot be sampled. Instead of a spacer above the box, move the
           inset INSIDE the box as padding-top: the box's own background (padding-box by default)
           then runs up under the status bar and the content moves exactly as the spacer would have
           moved it. An absolutely-positioned cover <img>/<video> (Next.js <Image fill>) is anchored
           to its containing block's padding box, so padding that block extends the image the same
           way. Not for a solid or gradient surface on top (the strip already matches those), a
           narrow card, a content-box-clipped background, or a fixed/sticky/absolute box (the header
           paths own those). */
        function bleedRaster(cs){var i=cs.backgroundImage;return !!i&&i!=='none'&&/url\(/i.test(i)&&cs.backgroundClip!=='content-box'&&cs.backgroundOrigin!=='content-box'}
        function bleedAt(sp,x,y){var st=topStack(x,y,document,0);for(var i=0;i<st.length&&i<24;i++){var n=st[i];if(!n||n===sp||n===document.documentElement||n===document.body)continue;if(n.id===topId||(n.dataset&&n.dataset.tangentIgnoreSafeTop==='true'))continue;var r=n.getBoundingClientRect();if(r.height<16)continue;var cs=getComputedStyle(n);if(topOccluder(n,r)){if(cs.position!=='absolute')return null;var cb=n.offsetParent;if(!cb||cb===document.body||cb===document.documentElement)return null;if(r.top>cb.getBoundingClientRect().top+2)return null;return cb}if(bleedRaster(cs))return n;if(topPick(n))return null}return null}
        function bleedTarget(sp){try{if(topPx<=0||!document.elementsFromPoint)return null;var prev=window.__tangentBleedEl;var live=prev&&prev.isConnected&&prev.__tangentBleedPad;var base;if(live){base=prev.getBoundingClientRect().top+flowTopPx}else{var sr=sp.getBoundingClientRect();base=sr.height>0?sr.bottom:sr.top}/* Only decide while the strip's bottom edge is on screen; scrolled past it, keep what was chosen rather than flip mechanisms under the reader. */if(base+2<0||base+2>=window.innerHeight)return live?prev:null;var w=window.innerWidth;var t=bleedAt(sp,Math.floor(w/2),base+2);if(!t)return null;if(bleedAt(sp,Math.floor(w*0.12),base+2)!==t||bleedAt(sp,Math.floor(w*0.88),base+2)!==t)return null;var cs=getComputedStyle(t);if(cs.position!=='static'&&cs.position!=='relative')return null;if(cs.display==='inline'||cs.display==='contents')return null;var r=t.getBoundingClientRect();if(r.width<w*0.9||r.height<flowTopPx*2)return null;var expect=(t===prev&&live)?base-flowTopPx:base;if(Math.abs(r.top-expect)>2)return null;return t}catch(e){return null}}
        function padBleed(t){if(t.dataset.tangentBleedPadSaved!=='true'){t.dataset.tangentBleedOrigPad=t.style.paddingTop||'';t.dataset.tangentBleedBasePad=px(getComputedStyle(t).paddingTop);t.dataset.tangentBleedPadSaved='true'}var tgt=(px(t.dataset.tangentBleedBasePad)+flowTopPx)+'px';if(t.__tangentBleedPad!==tgt||t.style.getPropertyValue('padding-top')!==tgt){t.style.setProperty('padding-top',tgt,'important');t.__tangentBleedPad=tgt}window.__tangentBleedEl=t}
        function unpadBleed(){var t=window.__tangentBleedEl;window.__tangentBleedEl=null;if(!t||!t.dataset||t.dataset.tangentBleedPadSaved!=='true')return;t.style.paddingTop=t.dataset.tangentBleedOrigPad||'';t.dataset.tangentBleedPadSaved='false';t.__tangentBleedPad=null}
        function paintStrip(el){try{var rect=el.getBoundingClientRect();if(rect.height<=0||rect.bottom<=0||rect.top>=window.innerHeight)return;var b=topBg(el,Math.max(0,rect.bottom));function set(k,v){if(el.style.getPropertyValue(k)!==v||el.style.getPropertyPriority(k)!=='important')el.style.setProperty(k,v,'important')}set('visibility',b?'visible':'hidden');set('background-color',b?(b.c||'transparent'):'transparent');set('background-image',b?(b.img||'none'):'none')}catch(e){}}
        /* Refresh only visible paint on scroll; layout repair retains its adaptive cooldown. */
        window.__tangentPaintTopStrip=function(){var el=document.getElementById(topId);if(el)paintStrip(el)};

        function spacer(id,h){const host=document.body||document.documentElement;let el=document.getElementById(id);if(!el){el=document.createElement('div');el.id=id;host.prepend(el)}else if(el.parentElement!==host){host.prepend(el)}el.setAttribute('aria-hidden','true');el.dataset.tangentIgnoreSafeTop='true';const hcs=getComputedStyle(host);const shell=vpShell(host);if(window.__tangentShellEl&&window.__tangentShellEl!==shell){unpadShell(window.__tangentShellEl);window.__tangentShellEl=null}if(shell){if(window.__tangentBleedEl)unpadBleed();if(host.dataset.tangentHostPadSaved==='true'){host.style.paddingTop=host.dataset.tangentHostOrigPad||'';host.dataset.tangentHostPadSaved='false';host.__tangentHostPad=null}padShell(shell);capNested(shell);window.__tangentShellEl=shell;el.style.cssText='display:none!important;';return}const hdisp=hcs.display;const flexRow=(hdisp==='flex'||hdisp==='inline-flex')&&((hcs.flexDirection||'row').indexOf('row')===0)&&(hcs.flexWrap||'nowrap')==='nowrap';const isGrid=(hdisp==='grid'||hdisp==='inline-grid');if(flexRow||isGrid){if(window.__tangentBleedEl)unpadBleed();if(host.dataset.tangentHostPadSaved!=='true'){host.dataset.tangentHostOrigPad=host.style.paddingTop||'';host.dataset.tangentHostBasePad=px(hcs.paddingTop);host.dataset.tangentHostPadSaved='true'}const tgt=(px(host.dataset.tangentHostBasePad)+flowTopPx)+'px';if(host.__tangentHostPad!==tgt){host.style.setProperty('padding-top',tgt,'important');host.__tangentHostPad=tgt}el.style.cssText='display:none!important;';return}if(host.dataset.tangentHostPadSaved==='true'){host.style.paddingTop=host.dataset.tangentHostOrigPad||'';host.dataset.tangentHostPadSaved='false';host.__tangentHostPad=null}const bleed=bleedTarget(el);if(window.__tangentBleedEl&&window.__tangentBleedEl!==bleed)unpadBleed();if(bleed){padBleed(bleed);el.style.cssText='display:none!important;';return}el.style.cssText='height:'+h+'!important;min-height:'+h+'!important;display:block!important;width:100%!important;flex:0 0 auto!important;grid-column:1 / -1!important;order:-2147483647!important;pointer-events:none!important;visibility:hidden!important;';paintStrip(el);const parent=el.parentElement;if(parent){const pcs=getComputedStyle(parent);const disp=pcs.display;const isCol=(disp==='flex'||disp==='inline-flex')?((pcs.flexDirection||'row').indexOf('column')===0):(disp==='grid'||disp==='inline-grid');const gap=isCol?(px(pcs.rowGap)||px(pcs.gap)):0;if(gap>0){el.style.setProperty('margin-bottom',(-gap)+'px','important')}else{el.style.removeProperty('margin-bottom')}}}
        /* Inserting the spacer (or padding the body/shell) above the current scroll position moves
           every element below it down by topPx. Browsers normally hide that with scroll anchoring —
           but pages that opt out (`overflow-anchor:none`, common in app feeds and virtualized lists)
           get no compensation, so an already-scrolled reader sees the page JUMP a status bar's worth
           the moment the inset lands. Measure a real flow element across the change and scroll by
           exactly the distance it moved. A no-op when the browser already compensated (dy ~ 0) or at
           scroll-top, and bounded so it can never run away. */

        /* Pick a reference the reader actually sees MOVE: the topmost element at a sample point that
           is not inside a fixed/sticky container (that content is supposed to move when we inset its
           container). `elementsFromPoint` gives the whole hit stack, so a transparent full-screen
           scrim / drag layer no longer hides the flow content beneath it. Three sample points, so an
           overlay or a gap at one of them doesn't cost us the compensation. */
        function flowRefAt(x,y){try{var st=document.elementsFromPoint?document.elementsFromPoint(x,y):[document.elementFromPoint(x,y)];for(var i=0;i<st.length&&i<12;i++){var e=st[i];if(!e||e===document.documentElement||e===document.body)continue;if(e.id===topId||(e.dataset&&e.dataset.tangentIgnoreSafeTop==='true'))continue;var bad=false;for(var n=e;n&&n!==document.documentElement;n=n.parentElement){var c=getComputedStyle(n).position;if(c==='fixed'||c==='sticky'){bad=true;break}}if(!bad)return e}}catch(err){}return null}
        function withScrollComp(fn){var y0=window.scrollY;if(y0<=0){fn();return}var w=window.innerWidth,h=window.innerHeight;var ref=flowRefAt(Math.floor(w/2),Math.floor(h/2))||flowRefAt(Math.floor(w/2),Math.floor(h/3))||flowRefAt(Math.floor(w/4),Math.floor(h*2/3));var r0=0;if(ref){try{r0=ref.getBoundingClientRect().top}catch(e){ref=null}}fn();if(!ref||!ref.isConnected)return;try{var dy=ref.getBoundingClientRect().top-r0;if(Math.abs(dy)>1&&Math.abs(dy)<=topPx*2+8)window.scrollBy(0,dy)}catch(e){}}
        function collect(root,out){if(!root)return out;const all=root.querySelectorAll?root.querySelectorAll('*'):[];all.forEach(el=>{out.push(el);if(el.shadowRoot)collect(el.shadowRoot,out)});return out}
        function restore(el){if(el.dataset.tangentSafeTopApplied!=='true')return;el.style.paddingTop=el.dataset.tangentOrigPad||'';el.style.height=el.dataset.tangentOrigH||'';el.style.minHeight=el.dataset.tangentOrigMh||'';el.style.top=el.dataset.tangentOrigTop||'';if(el.dataset.tangentOrigShadow!=null)el.style.boxShadow=el.dataset.tangentOrigShadow;if(el.dataset.tangentOrigTransform!=null)el.style.transform=el.dataset.tangentOrigTransform;el.dataset.tangentSafeTopApplied='false';el.dataset.tangentCoverPadded='false'}
        function bandShift(el){if(el.dataset.tangentOrigTransform==null){el.dataset.tangentOrigTransform=el.style.transform||''}var base=el.dataset.tangentOrigTransform;want(el,'transform',(base?base+' ':'')+'translateY('+topPx+'px)');el.dataset.tangentSafeTopApplied='true'}
        function depth(el){let d=0;for(let n=el;n&&n.parentElement;n=n.parentElement)d++;return d}
        function pinnedTop(el,cs,rect){if(cs.top!=='auto'&&px(cs.top)<=1)return true;return rect.top<=Math.max(1,topPx+1)}
        function isCandidate(el,cs,rect){if(el.id===topId||el.dataset.tangentIgnoreSafeTop==='true')return false;if(cs.display==='none'||cs.visibility==='hidden'||cs.opacity==='0')return false;if(cs.pointerEvents==='none'&&!el.querySelector('a,button,input,select,textarea,[role="button"],[role="link"],[tabindex],[onclick]'))return false;const pos=cs.position;if(pos!=='fixed'&&pos!=='sticky')return false;const maxH=Math.min(400,Math.max(240,window.innerHeight*0.45));if(rect.height<24||rect.height>maxH||rect.width<window.innerWidth*0.30)return false;const nearTop=rect.top<=topPx+80;const stickyReachesTop=pos==='sticky'&&cs.top!=='auto'&&px(cs.top)<=1&&rect.top<=window.innerHeight*1.5;if(rect.bottom<=0||(!nearTop&&!stickyReachesTop))return false;if(pos==='fixed'&&rect.top>=topPx-1)return false;return pinnedTop(el,cs,rect)}
        function topLevel(candidates){const chosen=[];candidates.sort((a,b)=>a.depth-b.depth||b.rect.width-a.rect.width);candidates.forEach(c=>{if(!chosen.some(p=>p.el!==c.el&&p.el.contains(c.el)))chosen.push(c)});return chosen}
        /* A header whose visible bar is a position:absolute inset:0 child (Apple's #globalnav >
           .globalnav-content, holding the logo + icons) does not move that content when we pad the
           header: padding stretches the child's box so its background still fills the reserved strip,
           but the content is laid out from the child's own top and stays under the status bar.
           Mirror the header's padding onto any such full-cover absolute child so its content shifts
           into the safe area while its background keeps covering the strip. Mark each padded child so
           the intruder pass below does NOT also bandShift it (padding + translate would double the
           offset, dragging the translucent bar down over the page — the "apple.com bleed"). Direct
           children only (no recursion) so nested cover layers don't compound. */
        function padCover(el){try{var ch=el.children;for(var i=0;i<ch.length&&i<40;i++){var k=ch[i];if(k.id===topId||(k.dataset&&(k.dataset.tangentIgnoreSafeTop==='true'||k.dataset.tangentCoverPadded==='true')))continue;var kcs=getComputedStyle(k);if((kcs.position==='absolute'||kcs.position==='fixed')&&kcs.top==='0px'&&kcs.bottom==='0px'&&kcs.height!=='auto'){if(k.dataset.tangentOrigPad==null){k.dataset.tangentOrigPad=k.style.paddingTop||''}k.style.setProperty('padding-top',(px(kcs.paddingTop)+topPx)+'px','important');k.dataset.tangentCoverPadded='true';k.dataset.tangentSafeTopApplied='true';if(window.__tangentInsetedEls)window.__tangentInsetedEls.push(k)}}}catch(e){}}
        /* Our insets are inline `!important`, which wins the CASCADE — but a site that drives its own
           header from JS (auto-hiding bars rewrite transform/top every scroll tick, some rewrite the
           whole `style.cssText`) REPLACES our declarations outright. The mutation lands between two
           throttled passes, so the header can sit under the status bar for most of a cooldown; with a
           per-frame rewriter it never gets inset at all. Record what we set, and treat "our own
           declaration is gone" as a reason to re-run the walk immediately. */
        function want(el,prop,val){if(el.style.getPropertyValue(prop)!==val||el.style.getPropertyPriority(prop)!=='important')el.style.setProperty(prop,val,'important');(el.__tangentWant=el.__tangentWant||{})[prop]=val}
        /* An auto-hiding bar slides out of the band, so the walk stops choosing it and restores it.
           When the reader scrolls back up the site slides it in again — un-inset, sitting over the
           status bar until the next walk. bandChanged() cannot rescue that: its one-bypass-per-300ms
           budget is spent during the ~200ms slide, so the inset landed a full cooldown (~485ms)
           later and the header visibly flashed under the bar on every scroll-up. Remember the bars
           we dropped and treat one re-entering the band as a reason to walk NOW. */
        function headerReturned(){var l=window.__tangentDropped||[];for(var i=0;i<l.length&&i<12;i++){var el=l[i];if(!el||!el.isConnected)continue;if(el.dataset&&el.dataset.tangentSafeTopApplied==='true')continue;try{var r=el.getBoundingClientRect();if(r.bottom>2&&r.top<topPx-1&&r.width>=window.innerWidth*0.3)return true}catch(e){}}return false}
        function insetsClobbered(){var list=window.__tangentInsetedEls||[];for(var i=0;i<list.length&&i<40;i++){var el=list[i];if(!el||!el.__tangentWant||!el.isConnected)continue;var w=el.__tangentWant;for(var k in w){if(el.style.getPropertyValue(k)!==w[k])return true}}var sh=window.__tangentShellEl;if(sh&&sh.isConnected&&sh.__tangentShellPad&&sh.style.getPropertyValue('padding-top')!==sh.__tangentShellPad)return true;var bl=window.__tangentBleedEl;if(bl&&(!bl.isConnected||(bl.__tangentBleedPad&&bl.style.getPropertyValue('padding-top')!==bl.__tangentBleedPad)))return true;return false}
        /* A border-box header with an explicit height needs its height grown by topPx, or the
           padding we add eats the content area instead of the box. Deriving that from the LIVE rect
           compounds on any header with `transition:height` (the shrink-on-scroll pattern): restore()
           clears our height, the box animates back over ~200ms, and the next pass measures a value
           that still contains most of our previous inset and adds topPx again — 56px ratcheted to
           200px across a scroll cycle. Keep a saved BASE instead (the same anti-ratchet pattern as
           tangentShellBasePad / tangentHostBasePad) and only refresh it from a measurement that has
           stopped moving, which is exactly when no transition is in flight. */
        function baseHeight(el){try{var tr=el.style.getPropertyValue('transition'),trp=el.style.getPropertyPriority('transition');var ph=el.style.getPropertyValue('height'),pm=el.style.getPropertyValue('min-height'),pp=el.style.getPropertyValue('padding-top');el.style.setProperty('transition','none','important');el.style.removeProperty('height');el.style.removeProperty('min-height');el.style.removeProperty('padding-top');var h=el.getBoundingClientRect().height;if(ph)el.style.setProperty('height',ph,'important');if(pm)el.style.setProperty('min-height',pm,'important');if(pp)el.style.setProperty('padding-top',pp,'important');if(tr)el.style.setProperty('transition',tr,trp);else el.style.removeProperty('transition');return h}catch(e){return 0}}
        function applyFixed(el,cs,rect){if(el.dataset.tangentOrigPad==null){el.dataset.tangentOrigPad=el.style.paddingTop||'';el.dataset.tangentOrigH=el.style.height||'';el.dataset.tangentOrigMh=el.style.minHeight||'';el.dataset.tangentOrigTop=el.style.top||''}want(el,'padding-top',(px(cs.paddingTop)+topPx)+'px');want(el,'top',Math.max(0,px(cs.top))+'px');if(cs.boxSizing==='border-box'&&cs.height!=='auto'){var bh=baseHeight(el);const newH=(bh>0?bh:rect.height)+topPx;want(el,'height',newH+'px');want(el,'min-height',newH+'px');}padCover(el);el.dataset.tangentSafeTopApplied='true'}
        function applySticky(el,cs){if(el.dataset.tangentOrigPad==null){el.dataset.tangentOrigPad=el.style.paddingTop||'';el.dataset.tangentOrigH=el.style.height||'';el.dataset.tangentOrigMh=el.style.minHeight||'';el.dataset.tangentOrigTop=el.style.top||'';el.dataset.tangentOrigShadow=el.style.boxShadow||''}want(el,'top',(px(cs.top)+topPx)+'px');const bg=cs.backgroundColor;if(bg&&bg!=='transparent'&&bg!=='rgba(0, 0, 0, 0)'){/* The viewport fill owns the cutout paint; an upward shadow would remain visible after this bar scrolls away. */}el.dataset.tangentSafeTopApplied='true'}
        function applyOverlay(el,cs){if(el.dataset.tangentOrigPad==null){el.dataset.tangentOrigPad=el.style.paddingTop||'';el.dataset.tangentOrigH=el.style.height||'';el.dataset.tangentOrigMh=el.style.minHeight||'';el.dataset.tangentOrigTop=el.style.top||''}want(el,'padding-top',(px(cs.paddingTop)+topPx)+'px');padCover(el);el.dataset.tangentSafeTopApplied='true'}
        function overlayHasBandContent(el){var kids=el.querySelectorAll?el.querySelectorAll('*'):[];for(var i=0;i<kids.length&&i<4000;i++){var k=kids[i];if(k.id===topId||(k.dataset&&k.dataset.tangentIgnoreSafeTop==='true'))continue;var kcs=getComputedStyle(k);if(kcs.display==='none'||kcs.visibility==='hidden'||kcs.opacity==='0'||kcs.position==='fixed')continue;var kr=k.getBoundingClientRect();if(kr.width>=6&&kr.height>=4&&kr.top<topPx-1&&kr.bottom>1)return true}return false}
        /* The walk's cooldown relaxes to 2000ms once the header set is stable, which bounds the cost of
           the full-document walk — but it also means a header mounted by an SPA route change can sit
           UNDER the status bar for up to a full cooldown (measured ~1.5s). Bypass the cooldown when,
           and only when, something NEW is actually painting in the band: sample the top-painted
           element at three points across the strip and compare identity with the previous sample. A
           correctly inset header's own background samples the same element every pass (no bypass), a
           newly mounted one does not. Rate-limited so a page animating under the bar can't turn this
           into a per-frame walk. */
        function bandSamples(){var out=[];try{var w=window.innerWidth;var y=Math.max(2,Math.floor(topPx*0.5));var xs=[Math.floor(w*0.25),Math.floor(w*0.5),Math.floor(w*0.75)];for(var i=0;i<xs.length;i++){var e=document.elementFromPoint(xs[i],y);out.push((e&&e.id===topId)?null:(e||null))}}catch(e){}return out}
        function bandChanged(now){if(topPx<=0)return false;if(now-(window.__tangentLastBypassMs||0)<300)return false;var s=bandSamples();var p=window.__tangentBandSamples||[];var ch=p.length!==s.length;for(var i=0;!ch&&i<s.length;i++){if(s[i]!==p[i])ch=true}window.__tangentBandSamples=s;if(ch)window.__tangentLastBypassMs=now;return ch}
        /* A document walk that already missed a frame budget can wait for a pause in scrolling.
           Keep a deadline for long flings and let missing spacers or clobbered headers repair now. */
        function deferHeaderScan(now,passCost){
            var quietDelay=140-(now-(window.__tangentLastScrollMs||0));
            if(passCost<12||quietDelay<=0||!window.__tangentLastHeaderInsetMs||
               !document.getElementById(topId)||!document.getElementById(styleId)||
               insetsClobbered()||headerReturned())return false;
            var waitingSince=window.__tangentHeaderScanWaitingSince||now;
            window.__tangentHeaderScanWaitingSince=waitingSince;
            var delay=Math.min(quietDelay,600-(now-waitingSince));
            if(delay<=0)return false;
            if(window.__tangentTrailingTimer)clearTimeout(window.__tangentTrailingTimer);
            window.__tangentTrailingTimer=setTimeout(function(){
                window.__tangentTrailingTimer=0;
                applyHeaderInsets();
            },delay);
            return true;
        }
        function applyHeaderInsets(){if(window.__tangentScheduleInsets!==schedule){window.__tangentScheduleInsets();return}if(skipHeader)return;if(!document.documentElement)return;if(topPx<=0){(window.__tangentInsetedEls||[]).forEach(restore);window.__tangentInsetedEls=[];return}if(document.hidden)return;const now=Date.now();const cd=window.__tangentCooldownMs||500;const since=now-(window.__tangentLastHeaderInsetMs||0);/* Cost-scaled throttle: a pass is a full-document getComputedStyle walk, ~5ms on a small page but 150-490ms on an ad-heavy one (nytimes, ~5k nodes) where DOM churn re-triggered it ~70 times in 25s, i.e. seconds of blocked main thread during load. Keep the walk to roughly 1/8 of the main thread: wait at least 8x the last pass's cost, and let the band-change/clobber bypasses fire only after 3x. Cheap pages (<~60ms) keep the plain 500/2000ms cooldown. */const passCost=window.__tangentLastPassCost||0;const cdc=Math.max(cd,passCost*8);if(since<cdc&&(since<passCost*3||(since>=cd&&!bandChanged(now)&&!insetsClobbered()&&!headerReturned()))){if(!window.__tangentTrailingTimer){window.__tangentTrailingTimer=setTimeout(function(){window.__tangentTrailingTimer=0;applyHeaderInsets()},cdc-since)}return;}if(since<cd&&!bandChanged(now)&&!insetsClobbered()&&!headerReturned()){if(!window.__tangentTrailingTimer){window.__tangentTrailingTimer=setTimeout(function(){window.__tangentTrailingTimer=0;applyHeaderInsets()},cd-since)}return;}if(window.__tangentTrailingTimer){clearTimeout(window.__tangentTrailingTimer);window.__tangentTrailingTimer=0}if(deferHeaderScan(now,passCost))return;window.__tangentHeaderScanWaitingSince=0;ensureStyle();withScrollComp(function(){spacer(topId,top)});var _prevInset=(window.__tangentInsetedEls||[]).slice();var retained=[];_prevInset.forEach(function(el){var cs=getComputedStyle(el);var w=el.__tangentWant||{};var intact=Object.keys(w).every(function(k){return el.style.getPropertyValue(k)===w[k]});if(el.isConnected&&el.__tangentAppliedPx===topPx&&el.__tangentAppliedPosition===cs.position&&intact){retained.push(el)}else{restore(el);el.__tangentWant=null}});const all=collect(document,[]);const candidates=[];const intruders=[];const overlays=[];const topBars=[];const headerCap=Math.min(400,Math.max(240,window.innerHeight*0.45));all.forEach(el=>{const cs=getComputedStyle(el);const pos=cs.position;if(pos!=='fixed'&&pos!=='sticky'&&pos!=='absolute')return;const rect=el.getBoundingClientRect();if(retained.indexOf(el)>=0)return;if((pos==='fixed'||pos==='sticky')&&el.id!==topId&&el.dataset.tangentIgnoreSafeTop!=='true'&&cs.display!=='none'&&cs.visibility!=='hidden'&&cs.opacity!=='0'&&rect.width>=window.innerWidth*0.6&&rect.height<=headerCap&&rect.top<=topPx+2&&rect.bottom>topPx){topBars.push(el)}if(pos!=='absolute'){if(pos==='sticky'&&cs.top!=='auto'&&px(cs.top)<=1&&window.__tangentStickyIO){try{window.__tangentStickyIO.observe(el)}catch(e){}}if(isCandidate(el,cs,rect))candidates.push({el,cs,rect,depth:depth(el)})}if((pos==='fixed'||pos==='absolute')&&el.id!==topId&&el.dataset.tangentIgnoreSafeTop!=='true'&&cs.display!=='none'&&cs.visibility!=='hidden'&&cs.opacity!=='0'&&rect.width>=6&&rect.height>=4&&rect.height<=160&&rect.top<=topPx-2&&rect.bottom>1){intruders.push({el,rect})}if((pos==='fixed'||pos==='absolute')&&el.id!==topId&&el.dataset.tangentIgnoreSafeTop!=='true'&&cs.display!=='none'&&cs.visibility!=='hidden'&&cs.opacity!=='0'&&rect.top<=1&&rect.height>headerCap&&rect.width>=window.innerWidth*0.6&&rect.bottom>topPx){overlays.push({el,cs})}});const chosen=topLevel(candidates.filter(function(c){return !retained.some(function(p){return p.contains(c.el)})}));const chosenKey=chosen.map(c=>c.el).join('|');window.__tangentStableCount=(chosenKey===window.__tangentLastChosenKey)?(window.__tangentStableCount||0)+1:0;window.__tangentCooldownMs=window.__tangentStableCount>=3?2000:500;window.__tangentApplyingHeaderInsets=true;window.__tangentInsetedEls=retained.slice();var sptWant=window.__tangentSptFloor||topPx;var sptCap=topPx+window.innerHeight*0.5;function sptMeas(el,pos){try{var _r=el.getBoundingClientRect();if((pos==='fixed'||pos==='sticky')&&_r.top<=topPx+2&&_r.width>=window.innerWidth*0.6&&_r.bottom>sptWant&&_r.bottom<=sptCap)sptWant=_r.bottom}catch(e){}}try{chosen.forEach(c=>{try{if(c.cs.position==='fixed')applyFixed(c.el,c.cs,c.rect);else applySticky(c.el,c.cs);window.__tangentInsetedEls.push(c.el);sptMeas(c.el,c.cs.position)}catch(e){}});var chosenEls=chosen.map(function(c){return c.el}).concat(retained);function isChosenEl(x){return chosenEls.some(function(h){return h===x||x.contains(h)})}var topIntruders=intruders.filter(function(it){if(it.el.dataset&&it.el.dataset.tangentCoverPadded==='true')return false;if(chosenEls.some(function(h){return h===it.el||it.el.contains(h)||h.contains(it.el)}))return false;return !intruders.some(function(o){return o.el!==it.el&&o.el.contains(it.el)&&!isChosenEl(o.el)})});topIntruders.forEach(function(it){try{bandShift(it.el);window.__tangentInsetedEls.push(it.el);sptMeas(it.el,getComputedStyle(it.el).position)}catch(e){}});overlays.forEach(function(ov){try{if(chosenEls.some(function(h){return h===ov.el||h.contains(ov.el)}))return;if(!overlayHasBandContent(ov.el))return;applyOverlay(ov.el,ov.cs);window.__tangentInsetedEls.push(ov.el)}catch(e){}});topBars.forEach(function(el){try{var _r=el.getBoundingClientRect();if(_r.top<=topPx+2&&_r.width>=window.innerWidth*0.6&&_r.bottom>sptWant&&_r.bottom<=sptCap)sptWant=_r.bottom}catch(e){}})}finally{try{var _applied=Math.max(window.__tangentSptApplied||0,Math.round(sptWant),window.__tangentSptFloor||topPx);window.__tangentSptApplied=_applied;setSPT(_applied)}catch(e){}/* Re-sample the strip's fill AFTER the headers have been inset. spacer() paints it at the top of the pass, when the bar that will end up under the strip has not been moved into place yet (and the previous pass's insets were about to be torn off by restore()), so that sample can read the page background straight through a not-yet-inset header — a white strip above wikipedia's grey bar. This second pass sees the final layout. */try{var _sp=document.getElementById(topId);if(_sp&&_sp.style.display!=='none')paintStrip(_sp)}catch(e){}try{var _now=window.__tangentInsetedEls||[];var _d=(window.__tangentDropped||[]).filter(function(e){return e&&e.isConnected&&_now.indexOf(e)<0});_prevInset.forEach(function(e){if(e&&_now.indexOf(e)<0&&_d.indexOf(e)<0)_d.push(e)});window.__tangentDropped=_d.slice(0,12)}catch(e){}window.__tangentInsetedEls.forEach(function(el){el.__tangentAppliedPx=topPx;el.__tangentAppliedPosition=getComputedStyle(el).position});updateHeaderFill();if(window.__tangentHeaderInsetObserver)window.__tangentHeaderInsetObserver.takeRecords();window.__tangentLastChosenKey=chosenKey;window.__tangentLastPassCost=Date.now()-now;window.__tangentLastHeaderInsetMs=Date.now();window.__tangentApplyingHeaderInsets=false;}}
        /* This paint-only layer exists only while a real header touches the safe-area edge.
           Keep it separate from the in-flow spacer, which must scroll away with the document. */
        function updateHeaderFill(){
            var id='tangent-pinned-header-fill',fill=document.getElementById(id),owner=null;
            if(topPx>0&&!skipHeader){
                var list=window.__tangentInsetedEls||[];
                for(var i=0;i<list.length;i++){
                    var el=list[i];if(!el.isConnected)continue;
                    var cs=getComputedStyle(el),r=el.getBoundingClientRect();
                    if((cs.position!=='fixed'&&cs.position!=='sticky')||cs.display==='none'||cs.visibility==='hidden'||r.width<innerWidth*.6||r.top>topPx+80||r.bottom<=topPx+4)continue;
                    if(cs.position==='sticky'&&Math.abs(r.top-px(cs.top))>2)continue;
                    if(cs.position==='fixed'&&r.top>px(cs.top)+2)continue;
                    var hit=document.elementFromPoint(innerWidth/2,Math.max(topPx+2,r.top+2));
                    if(hit&&!(el===hit||el.contains(hit)))continue;
                    owner=el;break;
                }
            }
            if(!owner){if(fill)fill.remove();return}
            if(!fill){fill=document.createElement('div');fill.id=id;fill.dataset.tangentIgnoreSafeTop='true';fill.setAttribute('aria-hidden','true');document.documentElement.appendChild(fill)}
            var opacity=1;for(var p=owner;p;p=p.parentElement){opacity*=parseFloat(getComputedStyle(p).opacity)||0}
            var ownerRect=owner.getBoundingClientRect();
            var bg=topBgAt(fill,Math.max(topPx+2,ownerRect.top+4),{r:255,g:255,b:255,a:1})||topBg(fill)||{c:'white'};
            var css='position:fixed!important;top:0!important;left:0!important;width:100%!important;height:'+topPx+'px!important;pointer-events:none!important;z-index:2147483646!important;background-color:'+(bg.c||'transparent')+'!important;background-image:'+(bg.img||'none')+'!important;opacity:'+opacity+'!important;';
            if(fill.__tangentFillCss!==css){fill.style.cssText=css;fill.__tangentFillCss=css}
        }
        /* Only paint/geometry is sampled during motion; never restore or re-pad a header per frame. */
        window.__tangentUpdateHeaderFill=updateHeaderFill;
        window.__tangentScheduleInsets=schedule;
        if(!window.__tangentFillEvents){
            window.__tangentFillEvents=true;
            var paintPending=false,until=0;
            function paintFrame(){paintPending=false;if(window.__tangentPaintTopStrip)window.__tangentPaintTopStrip();if(window.__tangentUpdateHeaderFill)window.__tangentUpdateHeaderFill();if(performance.now()<until)queuePaint()}
            function queuePaint(){if(!paintPending){paintPending=true;requestAnimationFrame(paintFrame)}}
            window.__tangentQueueTopPaint=queuePaint;
            document.addEventListener('scroll',function(){
                window.__tangentLastScrollMs=Date.now();
                queuePaint();
            },{passive:true,capture:true});
            document.addEventListener('transitionrun',function(){until=performance.now()+1500;queuePaint()},{passive:true,capture:true});
            document.addEventListener('animationstart',function(){until=performance.now()+1500;queuePaint()},{passive:true,capture:true});
        }

        function schedule(){if(window.__tangentScheduleInsets!==schedule){window.__tangentScheduleInsets();return}if(skipHeader)return;if(window.__tangentHeaderInsetPending)return;window.__tangentHeaderInsetPending=true;requestAnimationFrame(function(){window.__tangentHeaderInsetPending=false;applyHeaderInsets()})}
        if(topPx<=0||skipHeader){(window.__tangentInsetedEls||[]).forEach(restore);window.__tangentInsetedEls=[];updateHeaderFill()}
        withScrollComp(function(){spacer(topId,top)});
        if(window.__tangentHeaderInsetObserver){window.__tangentHeaderInsetObserver.disconnect();window.__tangentHeaderInsetObserver=null}
        if(!skipHeader){if(!window.__tangentStickyIO&&typeof IntersectionObserver==='function'){window.__tangentStickyIO=new IntersectionObserver(function(){schedule()},{threshold:0})}/* Run the first pass synchronously (not via rAF schedule) so the header inset lands in the SAME layout pass as the body spacer above. Deferring it one frame makes a fixed/sticky header visibly jump down after content has already shifted. The cooldown guard at the top of applyHeaderInsets makes this a no-op if a recent pass already ran (rapid re-inject); every SUBSEQUENT pass still goes through the rAF-debounced schedule(). */applyHeaderInsets();setTimeout(schedule,1000);setTimeout(schedule,3000);setTimeout(schedule,10000);window.__tangentHeaderInsetObserver=new MutationObserver(function(records){if(window.__tangentApplyingHeaderInsets)return;const allOurs=records.every(function(r){return r.target.dataset&&r.target.dataset.tangentIgnoreSafeTop==='true'});if(allOurs&&!insetsClobbered())return;if(window.__tangentQueueTopPaint)window.__tangentQueueTopPaint();schedule()});window.__tangentHeaderInsetObserver.observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['class','style','slot','hidden','aria-hidden']});if(!window.__tangentListenersBound){window.__tangentListenersBound=true;/* An auto-hiding bar is slid in by a CSS transition: the site writes the transform when the slide STARTS, so the mutation we see still shows the bar off-screen, and nothing at all fires when it lands. Without this the re-inset waited for the next cooldown and the header visibly sat over the status bar for ~485ms on every scroll-up. transitionend/animationend is the event that says the geometry finally settled. */document.addEventListener('transitionend',function(){schedule()},{passive:true,capture:true});document.addEventListener('animationend',function(){schedule()},{passive:true,capture:true});window.addEventListener('resize',function(){schedule()},{passive:true});window.addEventListener('load',function(){schedule()},{passive:true});if(document.fonts&&document.fonts.ready){document.fonts.ready.then(function(){schedule()}).catch(function(){})}document.addEventListener('visibilitychange',function(){if(!document.hidden)schedule()});var wrapHist=function(n){var o=history[n];if(typeof o==='function'&&!o.__tangentWrapped){var w=function(){var r=o.apply(this,arguments);schedule();setTimeout(schedule,300);return r};w.__tangentWrapped=true;try{history[n]=w}catch(e){}}};wrapHist('pushState');wrapHist('replaceState');window.addEventListener('popstate',function(){schedule();setTimeout(schedule,300)});}}
        })()
    """.trimIndent().replace("\n", "")
}

/** Set `document.documentElement.style.zoom = factor` (empty string when `factor == 1.0`). */
internal fun EngineSession.injectPageZoom(factor: Float) {
    val literal = if (factor == 1.0f) "''" else "'${"%.4f".format(Locale.US, factor)}'"
    val script = """
        javascript:(()=>{try{if(document.documentElement){document.documentElement.style.zoom=${literal};}}catch(e){}})()
    """.trimIndent().replace("\n", "")
    loadJavascriptUrl(script)
}
