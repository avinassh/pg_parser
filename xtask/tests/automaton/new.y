%token A B C
%right '+'
%%
s: e | A s | A C ;
e: e '+' e | B | '(' e ')' ;
