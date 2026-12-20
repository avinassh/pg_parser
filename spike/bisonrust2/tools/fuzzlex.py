# Differential lexer fuzz inputs: random concatenations of tricky fragments.
import random,struct,sys
random.seed(int(sys.argv[2]) if len(sys.argv)>2 else 1)
F=["'","''","E'","e'","\\\\","\\","U&'","u&\"","U&","\"","\"\"","$$","$a$","$1","$x","--","/*","*/","\n"," ","\t","\r",
   "1","0","9","0x","0X1F","0o7","0b1","_",".","..","e","E5","+","-","<",">","=","!","~","@","%","^","&","|","`","?","*","/",
   "UESCAPE","not","like","NOT","between","with","time","nulls","first","format","json","without","ordinality",
   "\\u0061","\\uD83D","\\uDE00","\\x41","\\xff","\\101","\\U0001F600","\\0","\\'","!0061","\\+01F600",
   "x'","b'","n'","N'","abc","ABC","AbC","é","Ä","\u00a0","::",":=",":","=>","<=",">=","<>","!=",";","(",")","[","]",",",
   "a"*70,"\"" + "Q"*70 + "\"","2147483648","2147483647","1_000","1__0","1.5e3","1e+","1.","1...2",".5","$2147483648","{","}","\\N"]
out=[]
N=int(sys.argv[3]) if len(sys.argv)>3 else 30000
for i in range(N):
    k=random.randint(1,8)
    s="".join(random.choice(F) for _ in range(k))
    out.append(s.encode())
with open(sys.argv[1],'wb') as f:
    f.write(struct.pack('<I',len(out)))
    for s in out: f.write(struct.pack('<BI',0,len(s))); f.write(s)
