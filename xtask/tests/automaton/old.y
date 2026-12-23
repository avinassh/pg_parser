%token A B D
%left '+'
%%
s: e | A s | D ;
e: e '+' e | B ;
