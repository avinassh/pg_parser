# gram.xml -> gen/rules.txt: "<num>\t<lhs>: <rhs...>" (empty rhs = %empty), plus has-action flag from actions.txt
import re,sys,html
x=open('gen/gram.xml').read()
g=x[x.index('<rules>'):x.index('</rules>')]
acts=set(int(m) for m in re.findall(r'^    (\d+) => r##',open('gen/actions.txt').read(),re.M))
out=[]
for m in re.finditer(r'<rule number="(\d+)"[^>]*>\s*<lhs>(.*?)</lhs>\s*<rhs>(.*?)</rhs>',g,re.S):
    n=int(m.group(1)); lhs=html.unescape(m.group(2))
    syms=[html.unescape(s) for s in re.findall(r'<symbol>(.*?)</symbol>',m.group(3))]
    if not syms: syms=['%empty']
    out.append("%d\t%d\t%s: %s"%(n+1,1 if n+1 in acts else 0,lhs,' '.join(syms)))
open('gen/rules.txt','w').write('\n'.join(out)+'\n')
print(len(out),'rules', len(acts),'with actions')
