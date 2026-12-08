import * as THREE from 'three';

const COLORS = { ground: 0x101011, floor: 0x272724, dark: 0x141412, blue: 0x7fa2ff, ultra: 0x0000f2, red: 0xff6b5e, green: 0x7ed79b, yellow: 0xedff45, ink: 0x08080a };
const STATES = { calm:{queue:3, crossing:false, ghost:false, intervention:false}, rising:{queue:9, crossing:false, ghost:true, intervention:false}, alert:{queue:15, crossing:true, ghost:false, intervention:false}, nothing:{queue:22, crossing:true, ghost:true, intervention:false}, open:{queue:7, crossing:false, ghost:true, intervention:true}, split:{queue:6, crossing:false, ghost:true, intervention:false}, reroute:{queue:8, crossing:false, ghost:true, intervention:false}, intervention:{queue:5, crossing:false, ghost:false, intervention:true}, cover:{queue:4, crossing:false, ghost:false, intervention:false}};

function makeRenderer(el) { const r = new THREE.WebGLRenderer({antialias:true, alpha:true}); r.setPixelRatio(Math.min(devicePixelRatio,2)); r.setClearColor(COLORS.ground,1); el.appendChild(r.domElement); return r; }
function mat(color, opacity=1, wire=false) { return new THREE.MeshBasicMaterial({color, transparent:opacity<1, opacity, wireframe:wire}); }
function lineMat(color, opacity=1) { return new THREE.LineBasicMaterial({color, transparent:opacity<1, opacity}); }
function poly(points,z,color,opacity=.18) { const shape = new THREE.Shape(points.map(p=>new THREE.Vector2(p[0],p[1]))); const g = new THREE.ShapeGeometry(shape); const m=mat(color,opacity); const mesh=new THREE.Mesh(g,m); mesh.rotation.x=-Math.PI/2; mesh.position.y=z; return mesh; }
function outline(points,z,color,dash=false) { const pts=points.map(p=>new THREE.Vector3(p[0],z,p[1])); pts.push(pts[0].clone()); const g=new THREE.BufferGeometry().setFromPoints(pts); const m=lineMat(color); return new THREE.Line(g,m); }
function box(scene,x,z,w,d,h,color,wire=false,opacity=1) { const g=new THREE.BoxGeometry(w,h,d); const m=mat(color,opacity,wire); const o=new THREE.Mesh(g,m); o.position.set(x,h/2-.02,z); scene.add(o); if(!wire){const e=new THREE.LineSegments(new THREE.EdgesGeometry(g),lineMat(COLORS.ink,.9));e.position.copy(o.position);scene.add(e)} return o; }
function person(scene,x,z,color=COLORS.blue,ghost=false) { const g=new THREE.CapsuleGeometry(.12,.34,3,6); const m=mat(color,ghost?.3:1,ghost); const o=new THREE.Mesh(g,m);o.position.set(x,.28,z);scene.add(o); if(!ghost){const e=new THREE.LineSegments(new THREE.EdgesGeometry(g),lineMat(COLORS.ink,.9));e.position.copy(o.position);scene.add(e)} return o; }
function label(scene,text,x,z,color=COLORS.blue) { const c=document.createElement('canvas');c.width=256;c.height=46;const ctx=c.getContext('2d');ctx.fillStyle='#'+color.toString(16).padStart(6,'0');ctx.font='500 15px monospace';ctx.fillText(text,4,28);const s=new THREE.Sprite(new THREE.SpriteMaterial({map:new THREE.CanvasTexture(c),transparent:true}));s.scale.set(1.75,.32,1);s.position.set(x,.035,z);s.rotation.x=-Math.PI/2;scene.add(s); }

function buildScene(el, stateName) {
  const state=STATES[stateName]||STATES.calm, scene=new THREE.Scene(), camera=new THREE.OrthographicCamera(-7,7,4.2,-4.2,.1,100); camera.position.set(7,9,8);camera.lookAt(0,0,0); const r=makeRenderer(el); const root=new THREE.Group();scene.add(root);
  root.add(new THREE.Mesh(new THREE.PlaneGeometry(16,10),mat(COLORS.floor))); root.children[0].rotation.x=-Math.PI/2;
  // Passage, zones, and concourse geometry.
  root.add(poly([[-6,-3.5],[6,-3.5],[6,-2.05],[-6,-2.05]],.012,COLORS.blue,.08)); root.add(outline([[-6,-3.5],[6,-3.5],[6,-2.05],[-6,-2.05]],.03,COLORS.blue));
  root.add(poly([[-3.6,-1.7],[1.4,-1.7],[1.4,2.6],[-3.6,2.6]],.013,COLORS.yellow,.06)); root.add(outline([[-3.6,-1.7],[1.4,-1.7],[1.4,2.6],[-3.6,2.6]],.03,COLORS.yellow));
  root.add(poly([[-6.6,2.2],[-4,2.2],[-4,4.2],[-6.6,4.2]],.013,COLORS.blue,.08)); root.add(outline([[-6.6,2.2],[-4,2.2],[-4,4.2],[-6.6,4.2]],.03,COLORS.blue));
  if(state.crossing){const ov=poly([[-2.2,-1.7],[1.4,-1.7],[1.4,-2.05],[-2.2,-2.05]],.035,COLORS.red,.5);root.add(ov); for(let x=-2.2;x<1.5;x+=.35){const pts=[[x,-1.7],[x+.28,-2.05]];root.add(outline(pts,.06,COLORS.red))}}
  // dashed passage lane
  for(let x=-5.4;x<5.8;x+=1.05) root.add(outline([[x,-2.78],[x+.55,-2.78]],.045,COLORS.bright||COLORS.blue));
  box(root,-4.7,3.25,1.6,.5,.55,COLORS.blue); box(root,-2.65,1.9,1.9,.7,.65,COLORS.yellow); box(root,-.35,1.9,1.9,.7,.65,COLORS.yellow); box(root,4.7,2.7,.55,2.4,.7,COLORS.dark); box(root,4.7,-.1,.55,2.3,.7,COLORS.dark); box(root,2.5,2.8,.45,.45,1.6,COLORS.blue); box(root,2.5,-.1,.45,.45,1.6,COLORS.blue);
  label(root,'01 ENTRY',-5.8,3.7,COLORS.blue); label(root,'02 QUEUE',-2.8,1.05,COLORS.yellow); label(root,'03 PASSAGE',3.1,-2.35,COLORS.blue);
  for(let i=0;i<state.queue;i++){const x=-2.9+(i%4)*.52, z=1.15+Math.floor(i/4)*.38; person(root,x,z,state.crossing&&i>8?COLORS.red:COLORS.blue,false)}
  [[-5.6,3.2],[-5.1,2.7],[-4.5,3.5],[-3.9,2.9],[0,-3],[2,-3.1],[4,-2.8]].forEach(p=>person(root,p[0],p[1],COLORS.green,false));
  if(state.intervention){box(root,.25,1.9,1.9,.7,.65,COLORS.green); label(root,'OPEN',.25,1.3,COLORS.green); for(let i=0;i<4;i++) person(root,.25+(i%2)*.45,1.1+Math.floor(i/2)*.35,COLORS.green,false)}
  if(state.ghost){ for(let i=0;i<7;i++){const g=person(root,-1.7+i*.48,.3+(i%3)*.35,COLORS.blue,true);g.scale.setScalar(1.15); } const future=outline([[-3,-1.5],[1.6,-1.5],[1.6,-.8],[-3,-.8]],.08,COLORS.blue);root.add(future) }
  function resize(){const w=el.clientWidth||600,h=el.clientHeight||400,aspect=w/h;camera.left=-7*aspect/1.5;camera.right=7*aspect/1.5;camera.top=4.2;camera.bottom=-4.2;r.setSize(w,h,false)} resize(); new ResizeObserver(resize).observe(el); let t=0; function loop(){t+=.02;if(state.crossing)root.children.forEach((o,i)=>{if(i===4)o.material.opacity=.25+.2*Math.sin(t*4)});r.render(scene,camera);requestAnimationFrame(loop)} loop(); }

document.querySelectorAll('[data-scene]').forEach(el=>buildScene(el,el.dataset.scene));
const frames=[...document.querySelectorAll('.frame')], count=document.getElementById('nav-count'); let current=0;
function go(n){current=Math.max(0,Math.min(frames.length-1,n));frames[current].scrollIntoView({behavior:'smooth'});count.textContent=String(current+1).padStart(2,'0')+' / 10'}
document.addEventListener('keydown',e=>{if(e.key==='ArrowRight'||e.key==='ArrowDown')go(current+1);if(e.key==='ArrowLeft'||e.key==='ArrowUp')go(current-1)});
const observer=new IntersectionObserver(es=>es.forEach(e=>{if(e.isIntersecting){current=frames.indexOf(e.target);count.textContent=String(current+1).padStart(2,'0')+' / 10'}}),{threshold:.55}); frames.forEach(f=>observer.observe(f));
