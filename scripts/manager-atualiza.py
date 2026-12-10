import os,re,sys,json,urllib.request
txt=os.environ["SECRET_VALUE"]
email=re.search(r"Login:\s*(\S+)",txt).group(1)
m=re.search(r"^- Senha:?\s*(.+)$",txt,re.M); senha=m.group(1).strip()
B="https://manager-cortex.devell.com.br"
def call(path,body=None,tok=None):
    h={"Content-Type":"application/json"}
    if tok: h["Authorization"]="Bearer "+tok
    r=urllib.request.Request(B+path,data=json.dumps(body).encode() if body is not None else None,headers=h,method="POST" if body is not None else "GET")
    try:
        with urllib.request.urlopen(r,timeout=900) as x: return x.status,json.loads(x.read() or b"{}")
    except urllib.error.HTTPError as e: return e.code,e.read().decode()[:300]
s,r=call("/api/login",{"email":email,"senha":senha}); print("login",s)
tok=r["token"] if s==200 else None
if tok:
    if sys.argv[1]=="lista":
        s,r=call("/api/usuarios",None,tok); print(s); 
        for u in (r if isinstance(r,list) else r.get("usuarios",[])): print(u.get("id"),u.get("email"),u.get("instancia"),u.get("imagem"))
    else:
        s,r=call("/api/usuarios/1/atualizar",{"imagem":sys.argv[2]},tok); print("atualizar",s,r)
