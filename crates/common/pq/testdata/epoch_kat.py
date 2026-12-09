# Independent derivation of the EpochXmss known-answer vector in `src/epoch.rs` from the formulas of
# docs/pq/SPEC.md section 7.1 alone, so a bug shared by signing and verification cannot pass.
# Run: python3 crates/common/pq/testdata/epoch_kat.py
import hashlib, struct

def sha(*parts): return hashlib.sha256(b''.join(parts)).digest()
def be4(x): return struct.pack('>I', x)
def be8(x): return struct.pack('>Q', x)

# Keccak-256 (original padding 0x01), straight from the Keccak reference.
RC=[0x0000000000000001,0x0000000000008082,0x800000000000808A,0x8000000080008000,0x000000000000808B,0x0000000080000001,0x8000000080008081,0x8000000000008009,0x000000000000008A,0x0000000000000088,0x0000000080008009,0x000000008000000A,0x000000008000808B,0x800000000000008B,0x8000000000008089,0x8000000000008003,0x8000000000008002,0x8000000000000080,0x000000000000800A,0x800000008000000A,0x8000000080008081,0x8000000000008080,0x0000000080000001,0x8000000080008008]
ROT=[[0,36,3,41,18],[1,44,10,45,2],[62,6,43,15,61],[28,55,25,21,56],[27,20,39,8,14]]
M=(1<<64)-1
def rol(x,n): return ((x<<n)|(x>>(64-n)))&M if n else x
def f(A):
    for rc in RC:
        C=[A[x][0]^A[x][1]^A[x][2]^A[x][3]^A[x][4] for x in range(5)]
        D=[C[(x-1)%5]^rol(C[(x+1)%5],1) for x in range(5)]
        A=[[A[x][y]^D[x] for y in range(5)] for x in range(5)]
        B=[[0]*5 for _ in range(5)]
        for x in range(5):
            for y in range(5):
                B[y][(2*x+3*y)%5]=rol(A[x][y],ROT[x][y])
        A=[[B[x][y]^((~B[(x+1)%5][y])&B[(x+2)%5][y]) for y in range(5)] for x in range(5)]
        A[0][0]^=rc
    return A
def keccak256(data):
    rate=136
    data=bytearray(data)+b'\x01'
    while len(data)%rate: data+=b'\x00'
    data[-1]|=0x80
    A=[[0]*5 for _ in range(5)]
    for off in range(0,len(data),rate):
        blk=data[off:off+rate]
        for i in range(rate//8):
            x,y=i%5,i//5
            A[x][y]^=int.from_bytes(blk[8*i:8*i+8],'little')
        A=f(A)
    out=b''
    for i in range(4):
        x,y=i%5,i//5
        out+=A[x][y].to_bytes(8,'little')
    return out
assert keccak256(b'').hex()=='c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470'

secret=bytes([1])*32
pub=bytes([2])*32
H=10; W=16; L=67
def sk(leaf,c): return sha(b'\x00',secret,be4(leaf),be4(c))
def F(leaf,c,s,x): return sha(b'\x01',pub,be4(leaf),be4(c),be4(s),x)
def chain(leaf,c,start,stop,x):
    for s in range(start,stop): x=F(leaf,c,s,x)
    return x
def leaf_pk(leaf):
    tops=[chain(leaf,c,0,15,sk(leaf,c)) for c in range(L)]
    return sha(b'\x02',pub,be4(leaf),*tops)
def node(level,j,l,r): return sha(b'\x03',pub,be4(level),be4(j),l,r)

levels=[[leaf_pk(i) for i in range(1<<H)]]
for lv in range(H):
    prev=levels[-1]
    levels.append([node(lv,j,prev[2*j],prev[2*j+1]) for j in range(len(prev)//2)])
root=levels[H][0]

leaf=5
msg=bytes([0xab])*32
r=sha(b'\x04',secret,be4(leaf),msg)
d=sha(b'\x05',r,pub,root,be4(leaf),msg)
digits=[]
for b in d: digits+= [b>>4, b&15]
cs=sum(15-x for x in digits)
digits+=[(cs>>8)&15,(cs>>4)&15,cs&15]
wots=[chain(leaf,c,0,digits[c],sk(leaf,c)) for c in range(L)]
auth=[levels[lv][(leaf>>lv)^1] for lv in range(H)]

TIMESTAMP=1_700_000_000
vf=TIMESTAMP-60; vu=vf+7200
digest=keccak256(b"base:block-epoch-cert:v1"+be8(8453)+bytes([0x01,H])+be8(vf)+be8(vu)+pub+root)
enc=bytes([0x01])+bytes([0x11])*897+bytes([0x22])*666+be8(vf)+be8(vu)+pub+root+be4(leaf)+r+b''.join(wots)+b''.join(auth)
print("root",root.hex()); print("r",r.hex()); print("checksum",cs,"digits",digits[-3:])
print("wots0",wots[0].hex()); print("auth9",auth[9].hex())
print("digest",digest.hex()); print("len",len(enc)); print("enc_sha",sha(enc).hex())
