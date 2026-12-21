// node mergecheck.js: the arc merge of sim.js (before P-2 step 0: fixpoint loop; original: two-pass scan) against the
// Rust sweep arcs::merge_connected_to_zero, on random arc sets (plan Amendment 11 (a), evidence §P-2.0). Standalone.
// Randomised equivalence: sim.js fixpoint merge (current) vs the Rust sweep (arcs::merge_connected_to_zero) vs the old two-pass scan.
const tol=0.02;
function fix(iv){let lo=1,hi=-1,fl=0;for(let ch=true;ch;){ch=false;for(const e of iv){if(lo>hi){if(e[0]<=0&&e[1]>=0){lo=e[0];hi=e[1];fl|=e[2];ch=true;}}else if(e[0]<=hi+tol&&e[1]>=lo-tol&&(e[0]<lo||e[1]>hi)){if(e[0]<lo)lo=e[0];if(e[1]>hi)hi=e[1];fl|=e[2];ch=true;}}}return lo<=hi?[lo,hi,fl]:null;}
function two(iv){let lo=1,hi=-1,fl=0;for(let p=0;p<2;p++)for(const e of iv){if(lo>hi){if(e[0]<=0&&e[1]>=0){lo=e[0];hi=e[1];fl|=e[2];}}else if(e[0]<=hi+tol&&e[1]>=lo-tol){if(e[0]<lo)lo=e[0];if(e[1]>hi)hi=e[1];fl|=e[2];}}return lo<=hi?[lo,hi,fl]:null;}
function sweep(iv){let cur=null,z=false;for(const e of iv){const cz=e[0]<=0&&0<=e[1];if(cur&&e[0]<=cur[1]+tol){if(e[1]>cur[1])cur[1]=e[1];cur[2]|=e[2];z=z||cz;}else{if(cur&&z)return cur;cur=[e[0],e[1],e[2]];z=cz;}}return cur&&z?cur:null;}
let s=12345;const r=()=>{s=(s*1103515245+12345)%2147483648;return s/2147483648;};
let bad=0,badTwo=0,N=200000;
for(let t=0;t<N;t++){const n=1+Math.floor(r()*7),iv=[];for(let i=0;i<n;i++){const c=(r()*2-1)*Math.PI,w=r()*0.8;let lo=c-w,hi=c+w,f=1<<Math.floor(r()*3);if(lo<-Math.PI){iv.push([lo+2*Math.PI,Math.PI,f]);lo=-Math.PI;}if(hi>Math.PI){iv.push([-Math.PI,hi-2*Math.PI,f]);hi=Math.PI;}iv.push([lo,hi,f]);}
 iv.sort((a,b)=>a[0]-b[0]||a[1]-b[1]);const a=JSON.stringify(fix(iv)),b=JSON.stringify(sweep(iv)),c=JSON.stringify(two(iv));if(a!==b){bad++;if(bad<4)console.log(JSON.stringify(iv),"fix",a,"sweep",b);}if(c!==b)badTwo++;}
console.log(`cases=${N} fixpoint!=sweep: ${bad}  twopass!=sweep: ${badTwo}`);
