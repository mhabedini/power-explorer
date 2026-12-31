// Drawn landscapes for the demo files: the same quiet shapes as the pictures inside the app.
function rnd(seed){let s=seed>>>0;return()=>{s=(s+0x6D2B79F5)>>>0;let t=s;t=Math.imul(t^t>>>15,t|1);t^=t+Math.imul(t^t>>>7,t|61);return((t^t>>>14)>>>0)/4294967296}}
function ridge(seed,rough){const r=rnd(seed),o=[];for(let k=0;k<7;k++)o.push([Math.pow(2,k)*.7*(.8+.4*r()),r()*6.28,Math.pow(rough,k)]);return x=>{let v=0,n=0;for(const[f,p,a]of o){v+=Math.sin(x*f*6.28+p)*a;n+=a}return v/n}}
const P={
 dusk:{sky:['#35205f','#b2467e','#ff8d62','#ffd98f'],sun:'#fff0c4',far:['#8d4a86','#5f3473','#3a2259'],sea:['#c4617e','#43265f'],ink:'#1d1138'},
 dawn:{sky:['#5f8fce','#a9c4e6','#ffd9c0','#ffe9cf'],sun:'#fffaf0',far:['#9db3d6','#6d87b8','#46608f'],sea:['#cfd6e6','#5d7cae'],ink:'#233457'},
 noon:{sky:['#1d7fd6','#5fb4ee','#b9e3fa','#e8f7ff'],sun:'#ffffff',far:['#8fc0d8','#4d8e96','#2c6b5d'],sea:['#4fb6d2','#14618f'],ink:'#17413d'},
 night:{sky:['#050d29','#0d2350','#1d4672','#2f6b84'],sun:'#eaf6ff',far:['#1f4263','#142d4b','#0b1b33'],sea:['#1f5570','#071530'],ink:'#050c1c'},
 autumn:{sky:['#7fa6c9','#c4d3da','#f3e2c4','#f8edd6'],sun:'#fffdf2',far:['#a9a5ad','#b26a3c','#8a3f22'],sea:['#d8b98a','#6b5a5e'],ink:'#3c1c18'},
 fog:{sky:['#93a9b5','#b9c8ce','#dbe2e2','#eef0ec'],sun:'#ffffff',far:['#b4c2c8','#8ba0aa','#5f7885'],sea:['#c9d3d5','#7d939d'],ink:'#2f434d'}
};
function scene(c,w,h,o){
 const p=P[o.p],r=rnd(o.seed||1),t=o.t||0,H=o.horizon||.62,g=(a,b,cs,x)=>{const q=x?c.createLinearGradient(a,0,b,0):c.createLinearGradient(0,a,0,b);cs.forEach((k,i)=>q.addColorStop(i/(cs.length-1),k));return q};
 c.save();c.fillStyle=g(0,h*H,p.sky);c.fillRect(0,0,w,h*H+1);
 if(o.p=='night'){for(let i=0;i<260;i++){const x=r()*w,y=r()*h*H*.95,a=r();c.globalAlpha=.25+.75*a*Math.abs(Math.sin(t*.7+i));c.fillStyle='#fff';c.beginPath();c.arc(x,y,(.4+a*1.1)*w/1600,0,7);c.fill()}c.globalAlpha=1}
 if(o.aurora){c.globalCompositeOperation='screen';for(let b=0;b<3;b++){const f=ridge(90+b,.55);for(let x=0;x<w;x+=3){const u=x/w,y=h*(.30+.10*f(u*.55+t*.01+b*.3)+b*.045),l=h*(.18+.12*Math.abs(f(u*2.3+5+t*.02)));const q=c.createLinearGradient(0,y-l,0,y+h*.05);q.addColorStop(0,'rgba(90,60,220,0)');q.addColorStop(.45,'rgba(70,200,190,'+(.10+.10*Math.abs(f(u*6+b)))+')');q.addColorStop(.85,'rgba(120,255,170,'+(.22+.20*Math.abs(f(u*9+b*2)))+')');q.addColorStop(1,'rgba(120,255,170,0)');c.fillStyle=q;c.fillRect(x,y-l,3,l+h*.05)}}c.globalCompositeOperation='source-over'}
 const sx=w*(o.sx??.68),sy=h*(o.sy??.40),sr=h*(o.sr??.062);
 if(o.sun!==false){const q=c.createRadialGradient(sx,sy,0,sx,sy,sr*7);q.addColorStop(0,p.sun+'aa');q.addColorStop(.25,p.sun+'44');q.addColorStop(1,p.sun+'00');c.fillStyle=q;c.fillRect(0,0,w,h*H);c.fillStyle=p.sun;c.beginPath();c.arc(sx,sy,sr,0,7);c.fill()}
 for(let i=0;i<(o.clouds??4);i++){const cx=((r()+t*.0015*(1+i%3))%1.2-.1)*w,cy=h*H*(.12+.5*r()),cw=w*(.10+.16*r());c.globalAlpha=.16+.14*r();c.fillStyle=o.p=='night'?'#9fd0e0':'#ffffff';c.beginPath();for(let k=0;k<5;k++)c.roundRect(cx+(r()-.5)*cw*.8,cy+(k-2)*h*.011,cw*(.4+.6*r()),h*.013,h);c.fill()}c.globalAlpha=1;
 const hills=(n,base,amp,col,seed,rough,flat)=>{const f=ridge(seed,rough);c.fillStyle=col;c.beginPath();c.moveTo(0,h*H+1);for(let x=0;x<=w;x+=2){let v=(f(x/w*n)+1)/2;v=Math.pow(v,flat||1);c.lineTo(x,h*(base-amp*v))}c.lineTo(w,h*H+1);c.fill();return x=>h*(base-amp*Math.pow((f(x/w*n)+1)/2,flat||1))};
 const m=o.m??1;
 hills(1.1,H,.34*m,g(h*(H-.34*m),h*H,[p.far[0],p.sky[2]]),o.seed*3+1,.56,1.5);
 const mid=hills(1.5,H+.005,.27*m,g(h*(H-.27*m),h*H,[p.far[1],p.far[0]]),o.seed*5+2,.54,1.6);
 hills(1.9,H+.005,.13*m,g(h*(H-.13*m),h*H,[p.far[2],p.far[1]]),o.seed*7+3,.5,1.4);
 c.fillStyle=g(h*H,h,p.sea);c.fillRect(0,h*H,w,h*(1-H));
 for(let i=0;i<150;i++){const d=Math.pow(r(),1.5),y=h*(H+.006+(1-H)*d),l=w*(.012+.09*d)*(.4+r()),x=((r()+Math.sin(t*.5+i)*.004*(1+d*3))%1)*w;c.globalAlpha=(.05+.10*r());c.fillStyle=r()<.55?p.sun:p.ink;c.fillRect(x-l/2,y,l,Math.max(1,h*.0016*(1+d*2.4)))}
 if(o.sun!==false)for(let i=0;i<34;i++){const d=i/34,y=h*(H+.008+(1-H)*d),l=sr*(1.3+d*2.6)*(.45+.55*Math.abs(Math.sin(i*2.3+t*1.4)));c.globalAlpha=.55*(1-d*.75);c.fillStyle=p.sun;c.beginPath();c.roundRect(sx-l+Math.sin(i*1.7+t)*sr*.35,y,l*2,h*.0055,h);c.fill()}c.globalAlpha=1;
 const fr=o.front||'rocks';
 if(fr=='lighthouse'||fr=='rocks'||fr=='cabins'){const f=ridge(o.seed*11,.52),side=o.right?-1:1,X=x=>o.right?w-x:x;c.fillStyle=g(h*.6,h,[p.ink,p.ink]);c.beginPath();c.moveTo(X(0),h);const top=x=>h*(.80+.012*f(x/w*3))+Math.pow(x/(w*.62),3)*h*.2;for(let x=0;x<=w*.66;x+=2)c.lineTo(X(x),Math.min(h,top(x)));c.lineTo(X(w*.66),h);c.fill();
  if(fr=='lighthouse'){const x=X(w*.2),b=top(w*.2)+h*.01,H2=h*.46,W1=h*.044,W2=h*.028;const beam=o.beam??(o.p=='dusk'||o.p=='night');if(beam){const a=Math.sin(t*.55)*.05-.05;for(const s of[1,-1]){const q=c.createLinearGradient(x,0,x+s*w*.75,0);q.addColorStop(0,'rgba(255,240,180,.55)');q.addColorStop(1,'rgba(255,240,180,0)');c.fillStyle=q;c.beginPath();c.moveTo(x,b-H2*1.07);c.lineTo(x+s*w*.75,b-H2*1.07+w*(a*s-.055));c.lineTo(x+s*w*.75,b-H2*1.07+w*(a*s+.055));c.fill()}}
   const bands=7;for(let i=0;i<bands;i++){const y0=b-H2*i/bands,y1=b-H2*(i+1)/bands,a=W1+(W2-W1)*i/bands,d=W1+(W2-W1)*(i+1)/bands;c.fillStyle=g(x-a,x+a,i%2?['#ffffff','#f1e4e4','#a99ab8']:['#ef5a4d','#d63a3a','#7d1f3a'],1);c.beginPath();c.moveTo(x-a,y0+1);c.lineTo(x+a,y0+1);c.lineTo(x+d,y1);c.lineTo(x-d,y1);c.fill()}
   c.fillStyle=p.ink;c.fillRect(x-W2*1.5,b-H2-h*.008,W2*3,h*.010);c.fillStyle=beam?'#fff3b8':'#dff1fb';c.fillRect(x-W2*.8,b-H2-h*.052,W2*1.6,h*.045);c.fillStyle='#c93337';c.beginPath();c.moveTo(x-W2*1.15,b-H2-h*.051);c.quadraticCurveTo(x,b-H2-h*.115,x+W2*1.15,b-H2-h*.051);c.fill()}
  if(fr=='cabins'){for(let i=0;i<4;i++){const x=X(w*(.07+i*.115)),s=h*(.085-.008*i),y=top(w*(.07+i*.115))+h*.012;c.strokeStyle=p.ink;c.fillStyle=g(y-s,y,['#e0503f','#a92a2c']);c.fillRect(x-s*.75,y-s*.85,s*1.5,s*.85);c.fillStyle='#4b2130';c.beginPath();c.moveTo(x-s*.92,y-s*.8);c.lineTo(x,y-s*1.5);c.lineTo(x+s*.92,y-s*.8);c.fill();c.fillStyle='#ffe3a1';for(const k of[-.42,.12])c.fillRect(x+s*k,y-s*.62,s*.28,s*.3);c.fillStyle='#fff';c.fillRect(x-s*.75,y-s*.09,s*1.5,s*.05)}}}
 if(fr=='pines'){for(let row=0;row<2;row++)for(let i=0;i<26;i++){const x=(i+r()*.8)/25*w,s=h*(.10+.11*r())*(1+row*.5),y=h*(.93+row*.08)+Math.sin(i)*h*.012;c.fillStyle=row?p.ink:p.far[2];for(let k=0;k<4;k++){const a=s*(.13+.085*k),q=y-s+s*.22*k;c.beginPath();c.moveTo(x,q-s*.08);c.lineTo(x+a,q+s*.27);c.lineTo(x-a,q+s*.27);c.fill()}c.fillRect(x-s*.02,y-s*.1,s*.04,s*.2)}c.fillStyle=p.ink;c.fillRect(0,h*.955,w,h*.05)}
 if(fr=='boat'){const x=w*(o.bx??(.3+.0025*t)),y=h*.80+Math.sin(t*1.1)*h*.004,s=h*.19;c.save();c.translate(x,y);c.rotate(Math.sin(t*.9)*.018);c.fillStyle='#fff';c.beginPath();c.moveTo(s*.05,-s*1.35);c.quadraticCurveTo(s*.75,-s*.7,s*.72,-s*.12);c.lineTo(s*.05,-s*.12);c.fill();c.fillStyle='#ffcf5c';c.beginPath();c.moveTo(-s*.03,-s*1.15);c.quadraticCurveTo(-s*.38,-s*.6,-s*.52,-s*.12);c.lineTo(-s*.03,-s*.12);c.fill();c.fillStyle=p.ink;c.fillRect(-s*.015,-s*1.42,s*.04,s*1.4);c.fillStyle='#d63a3a';c.beginPath();c.moveTo(-s*.72,-s*.05);c.lineTo(s*.86,-s*.05);c.quadraticCurveTo(s*.62,s*.22,s*.45,s*.24);c.lineTo(-s*.5,s*.24);c.fill();c.restore();c.globalAlpha=.22;c.fillStyle='#fff';for(let i=0;i<6;i++){c.beginPath();c.roundRect(x-s*(.6-i*.03),y+s*(.24+i*.09),s*(1.25-.1*i),h*.004,h);c.fill()}c.globalAlpha=1}
 if(o.birds!==false&&o.p!='night'){c.strokeStyle=p.ink;c.lineWidth=h*.0028;c.lineCap='round';for(let i=0;i<5;i++){const x=w*(.42+.05*i+.004*t+.02*r()),y=h*(.20+.05*r()),s=h*.013*(1+r()*.5),f=Math.sin(t*5+i*2)*.5;c.beginPath();c.moveTo(x-s,y-s*f);c.quadraticCurveTo(x-s*.4,y-s*.5,x,y);c.quadraticCurveTo(x+s*.4,y-s*.5,x+s,y-s*f);c.stroke()}}
 c.restore()}
const PHOTOS=[
 ['Lighthouse at dusk',{p:'dusk',seed:4,front:'lighthouse',sx:.70,sy:.46}],
 ['Red cabins',{p:'noon',seed:9,front:'cabins',sx:.8,sy:.16,sr:.045,m:1.15}],
 ['Aurora over the bay',{p:'night',seed:6,front:'cabins',right:true,sun:false,aurora:true,clouds:0,m:.85}],
 ['Harbour at dawn',{p:'dawn',seed:12,front:'boat',sx:.62,sy:.44,bx:.32}],
 ['Autumn ridge',{p:'autumn',seed:21,front:'pines',sx:.3,sy:.3,horizon:.74,m:1.35}],
 ['Fog on the water',{p:'fog',seed:17,front:'pines',sx:.72,sy:.3,m:.8,clouds:8}],
 ['Last ferry',{p:'dusk',seed:31,front:'boat',sx:.38,sy:.5,sr:.08,bx:.66,m:.6}],
 ['North shore',{p:'noon',seed:44,front:'lighthouse',right:true,sx:.3,sy:.2,sr:.05,m:.9,beam:false}]];
