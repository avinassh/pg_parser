# compare Rust JSON (rust.json) against libpg_query JSON (sel.json) for covered stmts
import json,sys,collections
C={}
for line in open(sys.argv[1],encoding='utf-8',errors='surrogateescape'):
    i,j=line.rstrip('\n').split('\t',1); C[int(i)]=j
R={}
bad_json=0
for line in open(sys.argv[2],encoding='utf-8',errors='surrogateescape'):
    i,j=line.rstrip('\n').split('\t',1); R[int(i)]=j
def diff(a,b,path,out):
    if type(a)!=type(b): out.append((path,'type',repr(a)[:80],repr(b)[:80])); return
    if isinstance(a,dict):
        for k in set(a)|set(b):
            if k not in a: out.append((path+'/'+k,'missing_in_rust','',repr(b[k])[:80]))
            elif k not in b: out.append((path+'/'+k,'extra_in_rust',repr(a[k])[:80],''))
            else: diff(a[k],b[k],path+'/'+k,out)
    elif isinstance(a,list):
        if len(a)!=len(b): out.append((path,'len',str(len(a)),str(len(b)))); return
        for x,y in zip(a,b): diff(x,y,path+'[]',out)
    elif a!=b: out.append((path,'value',repr(a)[:80],repr(b)[:80]))
match=0; mism=0; cats=collections.Counter(); ex={}
textmatch=0
for i,rj in R.items():
    cj=C.get(i)
    if cj is None: cats['no_c_json']+=1; continue
    if rj==cj: textmatch+=1
    try: ra=json.loads(rj)
    except Exception as e: bad_json+=1; cats['rust_json_invalid']+=1; ex.setdefault('rust_json_invalid',(i,str(e),rj[:300])); mism+=1; continue
    ca=json.loads(cj); out=[]
    diff(ra,ca,'',out)
    if not out: match+=1
    else:
        mism+=1
        # category = innermost key path tail + kind of first diff
        p,k,x,y=out[0]
        key='/'.join([s for s in p.split('/') if s][-2:])+' '+k
        cats[key]+=1; ex.setdefault(key,(i,x,y))
print('rust_covered=%d matched=%d (%.2f%%) byte_identical=%d mismatched=%d invalid_json=%d'%(len(R),match,100*match/max(1,len(R)),textmatch,mism,bad_json))
for k,c in cats.most_common(40): print('%6d  %s   e.g. %s'%(c,k,ex.get(k)))
