// Serylane · Orbital weave. Analytic 3D curves, rendered offline for both desktops.
// Run: node scripts/direct/orbit.mjs src-gpui/assets/atlas
// No renderer, font, network or platform dependency. Bake the layers once; at runtime
// only their transforms change. Both desktops use the same normalized coordinates.
import { deflateSync, gzipSync, crc32 } from "node:zlib";
import { join } from "node:path";
import { writeFileSync } from "node:fs";

const dest = process.argv[2];
if (!dest) throw Error("Provide an output directory");

const { cos, sin, exp, hypot, PI, pow, abs, min, max, floor, ceil, round } = Math;
const tau = PI * 2;
const width = 736, height = 464, scale = 2, sub = 2;
const w = width * scale, h = height * scale, ss = scale * sub;
const pixels = new Float32Array(w*h*sub*sub*4);
const clamp = x => Math.max(0, Math.min(1,x));
const mix = (a,b,t) => a.map((v,i)=> v*(1-t)+b[i]*t);
const ink = [172,153,242];
function blend(i,c,a){
  pixels[i] = pixels[i]*(1-a)+c[0]*a;
  pixels[i+1] = pixels[i+1]*(1-a)+c[1]*a;
  pixels[i+2] = pixels[i+2]*(1-a)+c[2]*a;
  pixels[i+3] = pixels[i+3]*(1-a)+255*a;
}

function halo(x,y,rx,ry,c,amount,angle=0) {
  const cw=cos(angle),sw=sin(angle);
  const dx=ceil(hypot(rx*cw,ry*sw)*3.2);
  const dy=ceil(hypot(rx*sw,ry*cw)*3.2);
  for(let j=max(0,floor((y-dy)*ss));j<min(ss*height,(y+dy)*ss);j++)
    for(let i=max(0,floor((x-dx)*ss));i<min(ss*width,(x+dx)*ss);i++){
      const u=(i+.5)/ss-x, v=(j+.5)/ss-y;
      const d=((u*cw+v*sw)/rx)**2+((v*cw-u*sw)/ry)**2;
      if(d<9) blend((j*width*ss+i)*4,c,exp(-d)*amount);
    }
}
function dot(x,y,r,c,a=1){
  for(let j=max(0,floor((y-r)*ss)); j<min(ss*height,(y+r)*ss);j++)
    for(let i=max(0,floor((x-r)*ss)); i<min(ss*width,(x+r)*ss);i++){
      if(((i+.5)/ss-x)**2+((j+.5)/ss-y)**2<r*r)blend((j*width*ss+i)*4,c,a);
    }
}
// Butt-joined segments, sampled orthogonal to the line to retain subpixel detail.
function stroke([u,v],[x,y],size,c,a){
  const dx=x-u,dy=y-v, length=hypot(dx,dy);
  if(!length)return;
  const r=size/2+.5/ss;
  const x0=max(0,floor((min(u,x)-r)*ss)),x1=min(width*ss,ceil((max(u,x)+r)*ss));
  const y0=max(0,floor((min(v,y)-r)*ss)),y1=min(height*ss,ceil((max(v,y)+r)*ss));
  for(let j=y0;j<y1;j++)for(let i=x0;i<x1;i++) {
    const xx=(i+.5)/ss-u, yy=(j+.5)/ss-v;
    const t=(xx*dx+yy*dy);
    if(t<0||t>=length*length)continue;
    const d=abs(yy*dx-xx*dy)/length;
    if(d<r)blend((j*width*ss+i)*4,c,clamp((r-d)*ss)*a);
  }
}

const cx=width/2,cy=height/2;
// Project a warped torus. u follows a thread; v picks a strand around the tube.
// A small lens term opens the two crossings without a hard mask.
function point(u,v){
  const co=cos(v), si=sin(v);
  const x=70*co+(105+7*si*si)*cos(u);
  const c=cos(u), b=co*c;
  const y=(114+(29-2*c*c)*co*co)*sin(u)+co*(35-35*((1-b)/2)**2)-.38*si**3*x - 12*b*sin(u);
  return [cx+x+12*exp(-((x/65)**2))*y/112,cy+y*(1+.127*exp(-((x/76)**2)-(((abs(y)-98)/54)**2))),si+sin(u)];
}
// Depth sort short segments, not whole ellipses, so the two lobes weave.
function yarn(i,n,density){
  const v=i*tau/n;
  let p=point(0,v);
  for(let j=1;j<=560;j++){
    const u=j*tau/560;
    const q=point(u,v);
    const x=(q[0]-cx)/175, y=(q[1]-cy)/170;
    const highlight=pow(abs(sin(v)),3)*.71+.46*exp(-(((abs(y)-.66)/.08)**2));

    const blendTeal=pow(abs(x),14)+.92*exp(-(((abs(y)-.67)/.081)**2) - (((x-y*.33)/.19)**2));
    let c=mix([116,181,255],[240,133,244],clamp(highlight - .10 - .35*Math.tanh(x*y*12)));
    c=mix(c,[120,233,247],clamp(blendTeal));
    const alpha=.66+.1*highlight;
    segments.push([p,q,.89,c,alpha*density]);
    p=q;
  }
}
function rings(){
  for(let i=0;i<90;i++){
    const t=i*tau/90;
    dot(cx+211*cos(t),cy+209*sin(t),i%5===0?2.2:1,ink,.68);
  }
}
function u32(x){ const b=Buffer.alloc(4); b.writeUInt32BE(x); return b; }
function chunk(id,b) {
  const bytes=Buffer.concat([Buffer.from(id), b]);
  return Buffer.concat([u32(b.length),bytes,u32(crc32(bytes))]);
}

// Downsample premultiplied colours. Unmultiply only at the PNG boundary, then
// use the lossless Sub predictor to keep the transparent halo inexpensive.
function save(name, size) {
  const cols = size ? size * scale : w, rows = size ? size * scale : h;
  const left = (w-cols)/2, top = (h-rows)/2;
  const cool = size && Buffer.alloc(rows*(cols+1));
  const warm = size && Buffer.alloc(rows*(cols+1));
  const out = Buffer.alloc(rows*(cols*4+1));
  for(let y=0;y<rows;y++){
    let k=(y*(4*cols+1));
    out[k++]=1;
    const prev=[0,0,0,0];
    for(let x=0;x<cols;x++){
      let p=[0,0,0,0];
      for(let j=0;j<sub;j++)for(let i=0;i<sub;i++){
        const off=(((y+top)*sub+j)*w*sub+(x+left)*sub+i)*4;
        for(let t=0;t<4;t++)p[t]+=pixels[off+t];
      }
      const edge = cols !== w ? 1 : clamp(min(x,cols-1-x)/(scale*64))*clamp(min(y,rows-1-y)/(scale*22));
      const a=round(edge*edge*(3-2*edge)*p[3]/(sub*sub));
      if(size && a){
        // Recreate premultiplied RGBA as two tinted masks, magenta over blue.
        // Quantize only coverage, not the WebView's full-colour RGB image.
        const mix=clamp((255*p[0]/p[3]-114)/126);
        const pink=mix*a/255;
        const blue=(a/255-pink)/max(1e-6,1-pink);
        const i=y*(cols+1)+x+1;
        warm[i]=round(pink*31);
        cool[i]=round(blue*31);
      }
      for(let t=0;t<4;t++){
        const b=t===3?a:!a?0:round(255*p[t]/p[3]);
        out[k++]=b-prev[t];
        prev[t]=b;
      }
    }
  }
  writeFileSync(join(dest, name+".png"), Buffer.concat([Buffer.from("89504e470d0a1a0a","hex"),
    chunk("IHDR",Buffer.concat([u32(cols),u32(rows),Buffer.from([8,6,0,0,0])])),
    chunk("IDAT",deflateSync(out,{level:9})),chunk("IEND",Buffer.alloc(0))]));
  if(size) {
    mask(name+"-cool",cols,cool);
    mask(name+"-warm",cols,warm);
  }
  pixels.fill(0);
}

// At 1x, the renderer can project up to three source pixels onto one screen
// pixel. Pre-filter the coverage channels before motion so fine strands don't
// flicker or form high-contrast moiré bands. Browser artwork stays full-colour.
function filterCoverage(alpha, side) {
  const temp = Buffer.alloc(alpha.length);
  for (const [src, dst, stride] of [[alpha, temp, 1], [temp, alpha, side + 1]]) {
    for (let y = 2; y < side - 2; y++) {
      for (let x = 2; x < side - 2; x++) {
        const i = y * (side + 1) + x + 1; // first byte per row is PNG filter 0
        dst[i] = round((src[i-2*stride] + 4*src[i-stride] + 6*src[i]
          + 4*src[i+stride] + src[i+2*stride]) / 16);
      }
    }
  }
}

// GPUI animates alpha masks directly in its retained GPU scene. Bake tone
// separation once; never parse thousands of strokes during a resize. The
// embedded lossless PNG is encoded as an SVG sprite for the transform API.
function mask(name, side, alpha) {
  filterCoverage(alpha, side);
  const png = Buffer.concat([Buffer.from("89504e470d0a1a0a","hex"),
    chunk("IHDR",Buffer.concat([u32(side),u32(side),Buffer.from([8,3,0,0,0])])),
    chunk("PLTE",Buffer.alloc(32*3,255)),
    chunk("tRNS",Buffer.from(Array.from({length:32},(_,i)=>round(i*255/31)))),
    chunk("IDAT",deflateSync(alpha,{level:9})),chunk("IEND",Buffer.alloc(0))]);
  const svg='<svg xmlns="http://www.w3.org/2000/svg" width="384" height="384">'+
    '<image width="384" height="384" href="data:image/png;base64,'+png.toString("base64")+'"/></svg>';
  writeFileSync(join(dest,name+".svgz"),gzipSync(svg,{level:9}));
}

const segments = [];
halo(cx,cy,176,178,[118,78,207],.46);
halo(cx,cy,108,108,[181,127,245],.26);
rings();
save("orbit");

// Split the tube at its innermost and outermost tangents, not a crop through
// the centre. Both lobes remain closed as the two planes breathe past one another.
for (const side of [-1, 1]) {
  const start = side < 0 ? 33 : -33;
  const wing=side<0?"orbit-left":"orbit-right";
  // A soft 9-thread overlap along the moving seam avoids a hard gap at full tilt.
  for(let i=start-4;i<start+66+4;i++) {
    const weight = clamp(min(i-start+5,start+70-i)/9);
    yarn(i,132,weight);
  }
  segments.sort(([a],[b]) => a[2] - b[2]);
  for(const s of segments) stroke(...s);
  segments.length = 0;
  halo(cx+32*side,cy+112*side,22,11,[96,213,255],.42,-.20);
  save(wing,384);
}
