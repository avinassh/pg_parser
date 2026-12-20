# Compare C (libpg_query base_yylex) and Rust token dumps per statement.
import re,collections,struct,sys
def load(fn):
    d={};cur=None
    for line in open(fn,encoding='utf-8',errors='surrogateescape'):
        if line.startswith('S '): cur=int(line[2:]); d[cur]=[]
        else: d[cur].append(line.rstrip('\n'))
    return d
def stm(fn):
    b=open(fn,'rb').read(); n=struct.unpack('<I',b[:4])[0]; p=4; v=[]
    for i in range(n):
        l=struct.unpack('<I',b[p+1:p+5])[0]; p+=5; v.append(b[p:p+l]); p+=l
    return v
c=load(sys.argv[1]); r=load(sys.argv[2]); s=stm(sys.argv[3])
cat=collections.Counter(); ex={}; ntok=sum(len(v) for v in c.values()); nerr=sum(1 for v in c.values() if v and v[-1].startswith('X'))
param=0
for i in c:
    if c[i]!=r[i]:
        if b'$' in s[i] and any('junk after parameter' in x for x in r[i]):
            # libpg_query patch 09 removes {param_junk}; vanilla PG reports this error
            param+=1; continue
        for a,b in zip(c[i]+['<none>'],r[i]+['<none>']):
            if a!=b: break
        key=(re.sub(r'[0-9]+','N',a.split('"')[0])[:60], re.sub(r'[0-9]+','N',b.split('"')[0])[:60])
        cat[key]+=1; ex.setdefault(key,(s[i][:200],a[:200],b[:200]))
print("statements=%d token_lines=%d C_errors=%d  param_junk_patch_diffs=%d other_mismatching_statements=%d"%(len(c),ntok,nerr,param,sum(cat.values())))
for k,v in cat.most_common(30): print(v,k,'\n    ',ex[k])
