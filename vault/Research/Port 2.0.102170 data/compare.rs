// Independent comparison. usage: cmp old new list.txt
use std::collections::{HashMap,HashSet,VecDeque,BTreeMap};
use std::fmt::Write;
const B:u64=0x1_0000_0000;
fn u32a(d:&[u8],o:usize)->u32{u32::from_le_bytes(d[o..o+4].try_into().unwrap())}
fn u64a(d:&[u8],o:usize)->u64{u64::from_le_bytes(d[o..o+8].try_into().unwrap())}
struct Sec{seg:String,name:String,a:u64,z:u64,o:u64}
struct M{d:Vec<u8>,s:Vec<Sec>,f:Vec<u64>,imp:Vec<String>,segs:Vec<(u64,u64)>}
fn nm(d:&[u8],o:usize)->String{String::from_utf8_lossy(&d[o..o+16]).trim_end_matches('\0').into()}
impl M{
 fn load(p:&str)->M{let d=std::fs::read(p).unwrap();let n=u32a(&d,16);let mut o=32;let(mut s,mut f,mut imp,mut segs)=(vec![],vec![],vec![],vec![]);
  for _ in 0..n{let(c,z)=(u32a(&d,o),u32a(&d,o+4) as usize);
   if c==0x19{segs.push((u64a(&d,o+24),u64a(&d,o+32)));for i in 0..u32a(&d,o+64) as usize{let q=o+72+80*i;s.push(Sec{name:nm(&d,q),seg:nm(&d,q+16),a:u64a(&d,q+32)-B,z:u64a(&d,q+40),o:u32a(&d,q+48) as u64});}}
   if c==0x26{let(mut i,e)=(u32a(&d,o+8) as usize,(u32a(&d,o+8)+u32a(&d,o+12)) as usize);let mut a=0u64;while i<e{let(mut v,mut h)=(0u64,0);loop{let b=d[i];i+=1;v|=((b&127) as u64)<<h;h+=7;if b&128==0{break}}if v==0{break}a+=v;f.push(a);}}
   if c==0x8000_0034{let b=u32a(&d,o+8) as usize;let(io,so,ic,fm)=(u32a(&d,b+8) as usize,u32a(&d,b+12) as usize,u32a(&d,b+16) as usize,u32a(&d,b+20));
     for i in 0..ic{let off=if fm==1{(u32a(&d,b+io+4*i)>>9) as usize}else if fm==2{(u32a(&d,b+io+8*i)>>9) as usize}else{(u64a(&d,b+io+16*i)>>32) as usize};let q=b+so+off;let e=d[q..].iter().position(|c|*c==0).unwrap();imp.push(String::from_utf8_lossy(&d[q..q+e]).into());}}
   o+=z;}
  M{d,s,f,imp,segs}}
 fn sec(&self,a:u64)->Option<&Sec>{self.s.iter().find(|s|a>=s.a&&a<s.a+s.z)}
 fn by(&self,a:u64,n:usize)->Option<&[u8]>{let s=self.sec(a)?;if s.o==0||s.name.contains("bss")||s.name=="__common"{return None}let n=n.min((s.a+s.z-a) as usize);let o=(s.o+a-s.a) as usize;self.d.get(o..o+n)}
 fn end(&self,f:u64)->u64{let i=self.f.partition_point(|x|*x<=f);let s=self.sec(f).unwrap();self.f.get(i).copied().unwrap_or(u64::MAX).min(s.a+s.z)}
 fn start(&self,a:u64)->u64{self.f[self.f.partition_point(|x|*x<=a)-1]}
 fn is_text(&self,a:u64)->bool{self.sec(a).map_or(false,|s|s.name=="__text"||s.name=="__text_startup")}
 fn code(&self,f:u64)->Vec<u32>{let e=self.end(f);self.by(f,(e-f) as usize).unwrap().chunks_exact(4).map(|w|u32::from_le_bytes(w.try_into().unwrap())).collect::<Vec<u32>>().into_iter().rev().skip_while(|w|*w==0).collect::<Vec<_>>().into_iter().rev().collect()}
 fn island(&self,mut a:u64)->u64{for _ in 0..4{if !self.is_text(a){break}let c=match self.by(a,12){Some(c) if c.len()==12=>c,_=>break};let x=u32a(c,0);
   if let Some((false,d))=br(x){a=(a as i64+d) as u64}else if let(Some((16,d)),true)=(adrp(x),u32a(c,8)==0xd61f_0200){a=((a&!0xfff) as i64+d) as u64+(u32a(c,4)>>10&0xfff) as u64}else{break}}a}
 fn ptr(&self,w:u64)->P{if w==0{return P::N(0)}if w>>63==1{return P::I(self.imp.get((w&0xffffff) as usize).cloned().unwrap_or("?".into()))}
   let v=w&0xf_ffff_ffff;let v=if v>=B{v-B}else{v};if (w>>36)&0xff==0 && self.sec(v).is_some()&& v>=0x8000{P::A(v)}else{P::N(w)}}
 // in __DATA*, whether a word is a pointer can't be told from the word alone: chains would say. Heuristic above.
}
#[derive(PartialEq,Debug,Clone)] enum P{N(u64),I(String),A(u64)}
#[derive(Clone,Copy,PartialEq,Debug)] enum R{Top,Pg(u64,u64),Oth,Mix}
fn sx(v:u64,b:u32)->i64{((v<<(64-b)) as i64)>>(64-b)}
fn adrp(x:u32)->Option<(usize,i64)>{if x&0x9f00_0000!=0x9000_0000{return None}Some(((x&31) as usize,sx((((x>>5&0x7ffff)<<2)|(x>>29&3)) as u64,21)<<12))}
fn cond(x:u32)->Option<i64>{ // short branches
 if x&0xff00_0000==0x5400_0000||x&0x7e00_0000==0x3400_0000{Some(sx((x>>5&0x7ffff) as u64,19)*4)}
 else if x&0x7e00_0000==0x3600_0000{Some(sx((x>>5&0x3fff) as u64,14)*4)}else{None}}
fn br(x:u32)->Option<(bool,i64)>{if x&0x7c00_0000==0x1400_0000{Some((x>>31==1,sx((x&0x3ff_ffff) as u64,26)*4))}else{None}}
fn addi(x:u32)->bool{x&0x7f80_0000==0x1100_0000}
fn mem(x:u32)->bool{x&0x3b00_0000==0x3900_0000}
fn kills(x:u32)->Vec<usize>{let(rd,rn,rt2,rs)=((x&31) as usize,(x>>5&31) as usize,(x>>10&31) as usize,(x>>16&31) as usize);
 if br(x).map_or(false,|b|b.0)||x&0xffff_fc1f==0xd63f_0000{let mut v:Vec<usize>=(0..19).collect();v.push(30);return v}
 if br(x).is_some()||cond(x).is_some()||x&0xfe00_0000==0xd600_0000{return vec![]}
 if x&0xffc0_0000==0xd500_0000{return if x&0x0020_0000!=0{vec![rd]}else{vec![]}}
 let g=x>>25&15;
 match g{ 8|9=>if rd==31&&x&0x2000_0000!=0{vec![]}else{vec![rd]}, 5|13=>vec![rd],
  4|6|12|14=>{ let v=x>>26&1==1; let k=x>>27&7; let mut o=vec![];
    if k==5{ // pairs
      if x>>22&1==1&&!v{o.push(rd);o.push(rt2)} if x>>23&1==1{o.push(rn)} }
    else if k==7{ let opc=x>>22&3; let load=opc!=0; let un=x>>24&1==1;
      if !un&&x>>21&1==1&&rt2&3==0{o.push(rd)} else if load&&!v{o.push(rd)}
      if !un&&x>>21&1==0&&x>>10&1==1{o.push(rn)} }
    else if k==3{ if !v{o.push(rd)} }
    else if v { if x>>23&1==1{o.push(rn)} }
    else {o.push(rd);o.push(rs);o.push(rt2)}
    o}
  7|15=>if x&0x5f20_fc00==0x1e20_0000||x&0xbfe0_fc00==0x0e00_3c00||x&0xbfe0_fc00==0x0e00_2c00{vec![rd]}else{vec![]},
  _=>vec![rd]}}
#[derive(Default,Clone)] struct D{len:Option<(usize,usize)>,real:Vec<(u64,u32,u32)>,unk:Vec<(u64,u32,u32)>,refs:Vec<(u64,u64,u64,u8)>,tbl:Vec<(u64,u64,u64)>}
fn meet(a:R,b:R)->R{match(a,b){(R::Top,x)|(x,R::Top)=>x,(x,y) if x==y=>x,_=>R::Mix}}
fn compare(o:&M,f:u64,n:&M,g:u64)->D{let mut r=D::default();let(a,b)=(o.code(f),n.code(g));if a.len()!=b.len(){r.len=Some((a.len()*4,b.len()*4));return r}
 let l=a.len();let sz=4*l as u64;
 // leaders
 let mut lead=vec![false;l+1];lead[0]=true;let mut pre=vec![false;l+1];pre[0]=true;
 for i in 0..l{let x=a[i];let mut t=|d:i64|{let k=i as i64+d/4;if k>=0&&(k as usize)<l{lead[k as usize]=true;pre[k as usize]=true}};
  if let Some(d)=cond(x){t(d);lead[i+1]=true;pre[i+1]=true}
  else if let Some((k,d))=br(x){if !k{t(d);lead[i+1]=true}}
  else if x&0xffff_fc1f==0xd61f_0000||x&0xffff_fc1f==0xd65f_0000||x&0xffe0_001f==0xd420_0000{lead[i+1]=true}}
 let st:Vec<usize>=(0..l).filter(|i|lead[*i]).collect();let ix:HashMap<usize,usize>=st.iter().enumerate().map(|(k,i)|(*i,k)).collect();
 let nb=st.len();let mut ins=vec![[R::Top;32];nb];ins[0]=[R::Oth;32];
 let orphan:Vec<usize>=(0..nb).filter(|k|!pre[st[*k]]&&*k>0&&{let p=a[st[*k]-1];br(p).map_or(false,|b|!b.0)||p&0xffff_fc1f==0xd61f_0000||p&0xffff_fc1f==0xd65f_0000||p&0xffe0_001f==0xd420_0000}).collect();
 let step=|s:&mut[R;32],i:usize|{let(x,y)=(a[i],b[i]);
   if let(Some((q,d)),Some((q2,e)))=(adrp(x),adrp(y)){if q==q2{s[q]=R::Pg((((f+4*i as u64)&!0xfff) as i64+d) as u64,(((g+4*i as u64)&!0xfff) as i64+e) as u64);return}}
   if x&0xffe0_ffe0==0xaa00_03e0{let(d,m)=((x&31) as usize,(x>>16&31) as usize);if d<31{s[d]=if m==31{R::Oth}else{s[m]}}return}
   for k in kills(x){if k<31{s[k]=R::Oth}} for k in kills(y){if k<31{s[k]=R::Oth}}};
 let mut wl:VecDeque<usize>=(0..nb).collect();let mut inq=vec![true;nb];
 let hasbr=a.iter().any(|x|x&0xffff_fc1f==0xd61f_0000);
 while let Some(k)=wl.pop_front(){inq[k]=false;let mut s=ins[k];if s.iter().all(|r|*r==R::Top){continue}
  let e=if k+1<nb{st[k+1]}else{l};for i in st[k]..e{step(&mut s,i)}
  let x=a[e-1];let mut suc=vec![];
  if let Some(d)=cond(x){let t=(e-1) as i64+d/4;if t>=0&&(t as usize)<l{suc.push(ix[&(t as usize)])}if k+1<nb{suc.push(k+1)}}
  else if let Some((false,d))=br(x){let t=(e-1) as i64+d/4;if t>=0&&(t as usize)<l{suc.push(ix[&(t as usize)])}}
  else if x&0xffff_fc1f==0xd61f_0000{suc.extend(&orphan)}
  else if x&0xffff_fc1f==0xd65f_0000||x&0xffe0_001f==0xd420_0000{}
  else if k+1<nb{suc.push(k+1)}
  // landing pads and the like: reached from calls; callee-saved registers may hold anything
  for t in suc{let mut c=ins[t];for q in 0..32{c[q]=meet(c[q],s[q])}if c!=ins[t]{ins[t]=c;if !inq[t]{inq[t]=true;wl.push_back(t)}}}}
 let _=hasbr;
 for k in 0..nb{let e=if k+1<nb{st[k+1]}else{l};let mut s=ins[k];
  for i in st[k]..e{let(x,y)=(a[i],b[i]);let at=4*i as u64;let(p,q)=(f+at,g+at);
   let mut rf=|r:&mut D,t:u64,u:u64,w:u8|{if t.wrapping_sub(f)<sz&&u.wrapping_sub(g)<sz{if t-f!=u-g{r.real.push((at,x,y))}}else{r.refs.push((at,t,u,w))}};
   if let(Some((c,d)),Some((c2,h)))=(br(x),br(y)){if c!=c2{r.real.push((at,x,y))}else{rf(&mut r,(p as i64+d) as u64,(q as i64+h) as u64,0)}}
   else if let(Some(d),Some(h))=(cond(x),cond(y)){if x!=y{let m=if x&0x7e00_0000==0x3600_0000{0xfff8_001f}else{0xff00_001f};if x&m!=y&m{r.real.push((at,x,y))}else{rf(&mut r,(p as i64+d) as u64,(q as i64+h) as u64,0)}}else{let t=(p as i64+d) as u64;if t.wrapping_sub(f)>=sz{rf(&mut r,t,(q as i64+h) as u64,0)}}}
   else if let(Some(c),Some(d))=(adrp(x),adrp(y)){if c.0!=d.0{r.real.push((at,x,y))}}
   else if x&0x9f00_0000==0x1000_0000&&y&0x9f00_0000==0x1000_0000{if x&31!=y&31{r.real.push((at,x,y))}let im=|x:u32|sx((((x>>5&0x7ffff)<<2)|(x>>29&3)) as u64,21);rf(&mut r,(p as i64+im(x)) as u64,(q as i64+im(y)) as u64,if f<=(p as i64+im(x)) as u64{0}else{0});}
   else if (addi(x)&&addi(y))||(mem(x)&&mem(y)){ if x&0xffc0_03ff!=y&0xffc0_03ff{r.real.push((at,x,y))}else{
     let im=|w:u32|(w>>10&0xfff) as u64; let w=if addi(x){0}else if x>>26&1==1&&x>>23&1==1{4}else{x>>30};
     match s[(x>>5&31) as usize]{R::Pg(u,v)=>{let sh=if addi(x)&&x>>22&1==1{12}else{w};rf(&mut r,u+(im(x)<<sh),v+(im(y)<<sh),if addi(x){1}else{(2+w) as u8})}
       R::Mix|R::Top=>if x!=y{r.unk.push((at,x,y))}, R::Oth=>if x!=y{r.real.push((at,x,y))}}}}
   else if x!=y{r.real.push((at,x,y))}
   else if x>>27&7==5 && x>>25&1==0{ if let R::Pg(u,v)=s[(x>>5&31) as usize]{rf(&mut r,u,v,1)} }
   step(&mut s,i)}}
 // jump tables: adr Xb, base ; ldrh/ldrb/ldrsw w,[Xt,Xi..] ; add ; br. The table itself is the last add-ref before the br.
 for i in 0..l{ if a[i]&0xffff_fc1f==0xd61f_0000 { if let Some(q)=r.refs.iter().filter(|q|q.3==1&&q.0<4*i as u64&&q.0+80>4*i as u64).filter(|q|o.sec(q.1).map_or(false,|s|s.name=="__const"&&s.seg=="__TEXT")).last(){ // bound
    let mut c=0;for j in (i.saturating_sub(24)..i).rev(){let x=a[j];if x&0x7f80_001f==0x7100_001f{c=(x>>10&0xfff) as u64+1;break}}
    r.tbl.push((q.1,q.2,c)) } } }
 r}
fn show(b:&[u8])->String{b.iter().map(|c|if(32..127).contains(c){*c as char}else{'.'}).collect()}
struct Q{q:VecDeque<(u64,u64)>,seen:HashMap<u64,u64>,conf:Vec<(u64,u64,u64)>,data:HashMap<(u64,u64,u8),Option<String>>,gl:BTreeMap<u64,HashSet<u64>>}
impl Q{
 fn push(&mut self,o:&M,n:&M,t:u64,u:u64){let(t,u)=if o.island(t)!=t||n.island(u)!=u{(o.island(t),n.island(u))}else{(t,u)};if !o.is_text(t)||!n.is_text(u){return}match self.seen.get(&t){Some(v)=>if *v!=u{self.conf.push((t,*v,u))},None=>{self.seen.insert(t,u);self.q.push_back((t,u))}}}
 // None: same as far as can be told. Some(why).
 fn refd(&mut self,o:&M,n:&M,t:u64,u:u64,k:u8,depth:u32)->Option<String>{
  if let Some(x)=self.data.get(&(t,u,k)){return x.clone()}
  self.data.insert((t,u,k),None);
  let r=self.refd2(o,n,t,u,k,depth);self.data.insert((t,u,k),r.clone());r}
 fn refd2(&mut self,o:&M,n:&M,t:u64,u:u64,k:u8,depth:u32)->Option<String>{
  let(Some(s),Some(v))=(o.sec(t),n.sec(u)) else{return Some("nowhere".into())};
  if (&s.seg,&s.name)!=(&v.seg,&v.name){return Some(format!("section {}.{} -> {}.{}",s.seg,s.name,v.seg,v.name))}
  if s.name.starts_with("__text"){ if o.start(t)-t!=n.start(u)-u {return Some("not the same place in a function".into())} if o.start(t)==t{self.push(o,n,t,u)}else{self.push(o,n,o.start(t),n.start(u))} return None}
  if s.name=="__stubs"||s.name=="__objc_stubs"{let g=|m:&M,t:u64|{let c=m.by(t,12).unwrap();let(a,l)=(u32a(c,0),u32a(c,4));let p=((t&!0xfff) as i64+adrp(a)?.1) as u64+((l>>10&0xfff) as u64)*8;Some(m.ptr(u64a(m.by(p,8)?,0)))};
    let(x,y)=(g(o,t),g(n,u));return if s.name=="__objc_stubs"||(x==y&&x.is_some()){None}else{Some(format!("stub {:?} -> {:?}",x,y))}}
  if s.seg=="__TEXT"{ let w=if k>=2{1usize<<(k-2)}else if k==9{16}else{64};
    let(x,y)=(o.by(t,w)?,n.by(u,w)?);let c=x.iter().zip(y).take_while(|p|p.0==p.1).count();
    if c==w||c==x.len(){return None}
    let need=if k==1{16}else{w};
    return Some(format!("{} at byte {c}: {:?} -> {:?}",if c<need{"DATA"}else{"soft"},show(x),show(y)))}
  if s.name.contains("bss")||s.name=="__common"||s.seg=="__DATA"||s.name.starts_with('_')&&!s.name.starts_with("__"){self.gl.entry(t).or_default().insert(u);
    if let(Some(x),Some(y))=(o.by(t,8),n.by(u,8)){let(x,y)=(o.ptr(u64a(x,0)),n.ptr(u64a(y,0)));match(&x,&y){(P::A(a),P::A(b)) if depth<4=>{return self.refd(o,n,*a,*b,1,depth+1).filter(|r|!r.starts_with("soft")).map(|r|format!("global's first word: {r}"))},_=>if x!=y{return Some(format!("global starts {:?} -> {:?}",x,y))}}}
    return None}
  // __DATA_CONST
  if t%8!=0{return None}
  let ws=|m:&M,t:u64|->Vec<P>{m.by(t,8*48).unwrap().chunks_exact(8).map(|w|m.ptr(u64a(w,0))).collect()};
  let(x,y)=(ws(o,t),ws(n,u));
  if k>=2{return if s.name=="__got"||true{match(&x[0],&y[0]){(P::A(a),P::A(b)) if depth<4=>self.refd(o,n,*a,*b,1,depth+1),(p,q)=>if p==q{None}else{Some(format!("word {:?} -> {:?}",p,q))}}}else{None}}
  let vt=matches!((&x[1],&x[2]),(P::N(a),P::N(b)) if *b>0&&*b<=128&&b.is_power_of_two()&&a%b==0)&&matches!(&x[0],P::N(0)|P::A(_));
  let lim=if vt{48}else{2};
  for i in 0..lim.min(x.len()).min(y.len()){match(&x[i],&y[i]){
    (P::A(a),P::A(b)) if depth<4=>{if vt&&i>=3&&(!o.is_text(*a)){break} if let Some(r)=self.refd(o,n,*a,*b,if o.is_text(*a){0}else{1},depth+1){if !r.starts_with("soft"){return Some(format!("word {i}: {r}"))}}}
    (P::A(_),P::A(_))=>{}
    (p,q)=>{if vt&&i>=3{ if p!=q{return Some(format!("vtable length? at word {i}"))} break} if p!=q{return Some(format!("word {i}: {:?} -> {:?}{}",p,q,if vt{" (vtable size/align)"}else{""}))}}}}
  None}
}
fn main(){let a:Vec<String>=std::env::args().collect();let(o,n)=(M::load(&a[1]),M::load(&a[2]));let _=(&o.segs,&n.segs);
 let list=std::fs::read_to_string(&a[3]).unwrap();let h=|s:&str|u64::from_str_radix(&s[2..],16).unwrap();
 let mut who:BTreeMap<(u64,u64),Vec<String>>=BTreeMap::new();
 for l in list.lines(){let p:Vec<&str>=l.split(' ').collect();who.entry((h(p[2]),h(p[3]))).or_default().push(format!("{}:{}",p[0],p[1]));}
 let mut q=Q{q:VecDeque::new(),seen:HashMap::new(),conf:vec![],data:HashMap::new(),gl:BTreeMap::new()};
 let mut root=vec![];
 for ((t,u),w) in &who{ if o.is_text(*t){ if !n.is_text(*u){println!("ROOT {t:#x}->{u:#x} not text in new {w:?}");continue}
    let(mut f,mut g)=(o.start(*t),n.start(*u)); if t-f!=u-g{ // an end of a range = start of next? try the function before
      if o.start(t-1)!=f||n.start(u-1)!=g{f=o.start(t-1);g=n.start(u-1);} if t-f!=u-g{println!("ROOT {t:#x}->{u:#x} OTHER PLACE in its function ({:#x} vs {:#x}) {w:?}",t-f,u-g);continue}}
    root.push((f,g,*t,*u,w.join(" ")));q.push(&o,&n,f,g);}
   else if o.sec(*t).is_some(){ let r=if n.sec(*u).is_none(){Some("nowhere".into())}else{q.refd(&o,&n,*t,*u,1,0)}; println!("DATAROOT {t:#x}->{u:#x} {} {} {w:?} {}",o.sec(*t).unwrap().name,r.clone().unwrap_or("same".into()),o.by(*t,24).map(show).unwrap_or_default()); } }
 let maxn:usize=a.get(4).map_or(400000,|x|x.parse().unwrap());
 let mut res:HashMap<u64,(u64,D,Vec<(u64,u64,u64,String)>)>=HashMap::new();
 while let Some((f,g))=q.q.pop_front(){ if res.len()>=maxn{break}
   if !o.is_text(f)||!n.is_text(g)||o.start(f)!=f||n.start(g)!=g{continue}
   let d=compare(&o,f,&n,g);let mut bad=vec![];
   // a function whose own code changed can't vouch for what it calls
   for (at,t,u,k) in d.refs.clone(){ if o.is_text(t)&&n.is_text(u){ if o.start(t)==t&&n.start(u)==u{q.push(&o,&n,t,u)}else if t-o.start(t)!=u-n.start(u)&&o.island(t)==t&&n.island(u)==u{bad.push((at,t,u,"another place".into()))}} else if let Some(w)=q.refd(&o,&n,t,u,k,0){bad.push((at,t,u,w))} }
   for (t,u,c) in d.tbl.clone(){let c=if c==0||c>2000{8}else{c} as usize;let(x,y)=(o.by(t,c),n.by(u,c));if x!=y{bad.push((0,t,u,format!("DATA jump table of {c}")))}}
   res.insert(f,(g,d,bad)); }
 eprintln!("compared {} pairs, {} conflicts, queue left {}",res.len(),q.conf.len(),q.q.len());
 let diff=|f:&u64|->Option<String>{let(_,d,bad)=res.get(f)?;let mut s=String::new();
   if let Some((a,b))=d.len{let _=write!(s," LEN {a}->{b}");} if !d.real.is_empty(){let _=write!(s," REAL {}",d.real.len());} if !d.unk.is_empty(){let _=write!(s," UNK {}",d.unk.len());}
   let h=bad.iter().filter(|b|!b.3.starts_with("soft")).count();if h>0{let _=write!(s," REF {h}");} if s.is_empty(){None}else{Some(s)}};
 let mut done=HashSet::new();
 for (f,g,_,_,_) in &root{ if !done.insert((*f,*g)){continue}
   let w:Vec<String>=root.iter().filter(|r|r.0==*f&&r.1==*g).map(|r|format!("{:#x}@{}",r.3,r.4)).collect();
   let Some((g2,d,bad))=res.get(f) else{continue}; if g2!=g{println!("FN {f:#x}->{g:#x} CONFLICT (seen as {g2:#x}) {w:?}");continue}
   let own=diff(f); let soft=bad.iter().any(|b|b.3.starts_with("soft"));
   println!("FN {f:#x}->{g:#x} {}{} {}",own.clone().unwrap_or(" SAME".into()),if soft{" (soft)"}else{""},w.join(" "));
   for(i,x,y) in d.real.iter().take(12){println!("   real +{i:#x} {x:08x} {y:08x}")} for(i,x,y) in d.unk.iter().take(6){println!("   unk +{i:#x} {x:08x} {y:08x}")}
   for b in bad.iter().take(10){println!("   ref +{:#x} {:#x} {:#x} {}",b.0,b.1,b.2,b.3)}
   let mut c=HashSet::new();for(at,t,u,_) in &d.refs{let(t,u)=(&o.island(*t),&n.island(*u));if o.is_text(*t)&&c.insert(*t){ if let Some(x)=diff(t){println!("   callee +{at:#x} {t:#x}->{u:#x}{x}")} if q.seen.get(t).map_or(false,|v|v!=u){println!("   callee +{at:#x} {t:#x}->{u:#x} CONFLICT with {:#x}",q.seen[t])}}}
 }
 for (t,us) in &q.gl{if us.len()>1{println!("GLOBAL {t:#x} -> {us:x?}")}}
 { // shortest way from a root to each function whose code changed
  let mut par:HashMap<u64,(u64,&str)>=HashMap::new();let mut qq=VecDeque::new();for r in &root{if par.insert(r.0,(0,&r.4)).is_none(){qq.push_back(r.0)}}
  while let Some(f)=qq.pop_front(){if let Some((_,d,_))=res.get(&f){for(_,t,_,_) in &d.refs{let t=o.island(*t);if o.is_text(t)&&!par.contains_key(&t){par.insert(t,(f,""));qq.push_back(t)}}}}
  for (f,(g,d,_)) in &res{if d.len.is_some()||!d.real.is_empty(){let mut s=format!("WAY {f:#x}->{g:#x}");let mut x=*f;for _ in 0..12{match par.get(&x){Some((0,w))=>{let _=write!(s," <- ROOT {}",&w[..w.len().min(90)]);break}Some((p,_))=>{x=*p;let _=write!(s," <- {x:#x}");}None=>{s+=" <- only through data";break}}}println!("{s}")}}}
 { let mut dm:HashMap<u64,HashMap<u64,u32>>=HashMap::new();let mut tb=0;for (_,(_,d,_)) in &res{tb+=d.tbl.len();for(_,t,u,_) in &d.refs{if !o.is_text(*t){*dm.entry(*t).or_default().entry(*u).or_default()+=1}}}
  println!("TABLES {tb}");
  for (t,u) in who.keys(){if !o.is_text(*t)&&o.sec(*t).is_some(){println!("DMAP {t:#x}->{u:#x} code says {:x?}",dm.get(t))}}}
 { let count=|m:&M|->HashMap<u64,(u32,u32,u32)>{let mut c:HashMap<u64,(u32,u32,u32)>=HashMap::new();let s=m.s.iter().find(|s|s.name=="__text").unwrap();
   let mut pg:Vec<Option<(usize,u64)>>=vec![];let mut last:[u64;32]=[0;32];let _=&mut pg;
   for i in 0..s.z/4{let pc=s.a+4*i;let x=u32a(&m.d,(s.o+4*i) as usize);if let Some((l,d))=br(x){let t=(pc as i64+d) as u64;if m.f.binary_search(&t).is_ok()&&m.f.binary_search(&pc).is_err(){let r=m.island(t);let e=c.entry(r).or_default();if l{e.0+=1}else{e.1+=1}}}
     else if let Some((r,d))=adrp(x){last[r]=((pc&!0xfff) as i64+d) as u64}else if x&0xffc0_0000==0x9100_0000&&last[(x>>5&31) as usize]!=0{let t=last[(x>>5&31) as usize]+(x>>10&0xfff) as u64;last[(x>>5&31) as usize]=0;if m.f.binary_search(&t).is_ok(){c.entry(m.island(t)).or_default().2+=1}}}
   for s in m.s.iter().filter(|s|s.seg.starts_with("__DATA")&&s.o!=0){for i in 0..s.z/8{if let P::A(a)=m.ptr(u64a(&m.d,(s.o+8*i) as usize)){if m.is_text(a)&&m.f.binary_search(&a).is_ok(){c.entry(m.island(a)).or_default().2+=1}}}} c};
   let(co,cn)=(count(&o),count(&n));let mut seen=HashSet::new();
   for r in &root{if seen.insert(r.0){let(x,y)=(co.get(&r.0).copied().unwrap_or_default(),cn.get(&r.1).copied().unwrap_or_default());if x!=y{println!("USERS {:#x}->{:#x} (bl,b,address) {x:?} -> {y:?} {}",r.0,r.1,root.iter().filter(|q|q.0==r.0).map(|q|q.4.as_str()).collect::<Vec<_>>().join(" "))}}}}
 let same=res.keys().filter(|f|diff(f).is_none()).count();println!("TOTAL {} same {}",res.len(),same);
 {let mut z=q.conf.clone();z.sort();z.dedup();for (t,a,b) in z{let d=compare(&o,t,&n,b);println!("CONF {t:#x} {a:#x} {b:#x} len {:?} real {} unk {} | first {:?}",d.len,d.real.len(),d.unk.len(),diff(&t))}}
 // functions with changes, all
 let mut ch:Vec<_>=res.iter().filter_map(|(f,r)|diff(f).map(|d|(*f,r.0,d))).collect();ch.sort();for (f,g,d) in ch{println!("CH {f:#x} {g:#x}{d}");for b in res[&f].2.iter().filter(|b|!b.3.starts_with("soft")).take(3){println!("     +{:#x} {:#x} {:#x} {}",b.0,b.1,b.2,b.3)}}
}
