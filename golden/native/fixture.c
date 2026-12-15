/* MIT OR Apache-2.0. ABI fixtures, NOT a substitute for five real APKs.
 * No host jni.h dependency: these declarations are the JNI C ABI subset. */
typedef int jint;
typedef long long jlong;
typedef float jfloat;
typedef double jdouble;
typedef void *jobject;
typedef void *jclass;
typedef void *jstring;
typedef void *jintArray;
typedef void **JNIEnv;
typedef void **JavaVM;
typedef union { jint i; jlong j; jfloat f; jdouble d; jobject l; } jvalue;
typedef struct { const char *name; const char *signature; void *fnPtr; } JNINativeMethod;
#define JCALL(e,n,t) ((t)((*e)[n]))
static jint seed;
__attribute__((constructor)) static void initialise(void) { seed = 7; }
jint Java_test_Native_add(JNIEnv *e,jclass c,jint a,jint b) {(void)e;(void)c;return a+b+seed;}
jlong Java_test_Native_wide(JNIEnv *e,jclass c,jint a,jlong b,jint d) {(void)e;(void)c;return b+a+d;}
jdouble Java_test_Native_floating(JNIEnv *e,jclass c,jfloat a,jdouble b) {(void)e;(void)c;return a+b;}
jint Java_test_Native_many(JNIEnv *e,jclass c,jint a,jint b,jint d,jint f,jint g,jint h,jint i,jint j) {(void)e;(void)c;return a+b+d+f+g+h+i+j;}
jstring Java_test_Native_greeting(JNIEnv *e,jclass c) {(void)c;return JCALL(e,167,jstring(*)(JNIEnv*,const char*))(e,"hello\xc0\x80world \xed\xa0\xbd\xed\xb8\x80");}
jstring Java_test_Native_echo(JNIEnv *e,jclass c,jstring s) {(void)c;const char *p=JCALL(e,169,const char*(*)(JNIEnv*,jstring,void*))(e,s,0);jstring result=JCALL(e,167,jstring(*)(JNIEnv*,const char*))(e,p);JCALL(e,170,void(*)(JNIEnv*,jstring,const char*))(e,s,p);return result;}
jint Java_test_Native_sum(JNIEnv *e,jclass c,jintArray a) {(void)c;jint len=JCALL(e,171,jint(*)(JNIEnv*,jobject))(e,a);jint *p=JCALL(e,187,jint*(*)(JNIEnv*,jintArray,void*))(e,a,0);jint sum=0;for(jint i=0;i<len;i++)sum+=p[i];JCALL(e,195,void(*)(JNIEnv*,jintArray,jint*,jint))(e,a,p,2);return sum;}
void Java_test_Native_mutate(JNIEnv *e,jclass c,jintArray a) {(void)c;jint values[2]={19,23};JCALL(e,211,void(*)(JNIEnv*,jintArray,jint,jint,const jint*))(e,a,1,2,values);}
void Java_test_Native_throws(JNIEnv *e,jclass c) {(void)c;jclass ex=JCALL(e,6,jclass(*)(JNIEnv*,const char*))(e,"java/lang/IllegalArgumentException");JCALL(e,14,jint(*)(JNIEnv*,jclass,const char*))(e,ex,"from native");}
jint Java_test_Native_callback(JNIEnv *e,jclass c,jint value) {void *m=JCALL(e,113,void*(*)(JNIEnv*,jclass,const char*,const char*))(e,c,"twice","(I)I");jvalue args[1];args[0].i=value;return JCALL(e,131,jint(*)(JNIEnv*,jclass,void*,const jvalue*))(e,c,m,args);}
static jint registered(JNIEnv *e,jclass c,jint x) {(void)e;(void)c;return x*3;}
jint JNI_OnLoad(JavaVM *v,void *reserved) {(void)reserved;JNIEnv *env=0;if(((jint(*)(JavaVM*,void**,jint))((*v)[6]))(v,(void**)&env,0x10006)!=0)return -1;jclass c=JCALL(env,6,jclass(*)(JNIEnv*,const char*))(env,"test/Native");JNINativeMethod m={"registered","(I)I",(void*)registered};return JCALL(env,215,jint(*)(JNIEnv*,jclass,const JNINativeMethod*,jint))(env,c,&m,1)==0?0x10006:-1;}
jint Java_test_Native_spin(JNIEnv *e,jclass c) {(void)e;(void)c;volatile jint n=0;for(;;)n++;}
/* Lazily bound libc imports: formatter, bounded resolver and an absent import. */
int snprintf(char *, unsigned long, const char *, ...);
typedef struct rd_addrinfo { int flags, family, socktype, protocol; unsigned int addrlen; char *canonname; void *addr; struct rd_addrinfo *next; } rd_addrinfo;
int getaddrinfo(const char *, const char *, const rd_addrinfo *, rd_addrinfo **);
void freeaddrinfo(rd_addrinfo *);
void *gethostbyname(const char *);
jstring Java_test_Native_format(JNIEnv *e,jclass c,jint v) {(void)c;char buf[64];snprintf(buf,sizeof buf,"%s|%d|%05x|%-3c|%lld","rd",v,0xab,'z',-1234567890123LL);return JCALL(e,167,jstring(*)(JNIEnv*,const char*))(e,buf);}
jint Java_test_Native_resolve(JNIEnv *e,jclass c) {
  (void)e; (void)c;
  rd_addrinfo hints={0}, *r=0;
  hints.flags=14; hints.family=2; hints.socktype=1;
  int status=getaddrinfo("127.0.0.1","80",&hints,&r);
  if(status!=0)return status;
  if(!r || r->family!=2 || r->socktype!=1 || r->protocol!=6 || r->addrlen!=16 || !r->canonname || !r->addr)return -100;
  unsigned char *a=(unsigned char *)r->addr;
  int valid=a[0]==2 && a[1]==0 && a[2]==0 && a[3]==80 && a[4]==127 && a[7]==1 && r->canonname[0]=='1' && !r->next;
  freeaddrinfo(r);
  return valid?0:-101;
}
int socket(int,int,int);
int connect(int,const void *,unsigned int);
long write(int,const void *,unsigned long);
long recv(int,void *,unsigned long,int);
int shutdown(int,int);
int close(int);
int *__errno(void);
#if defined(__aarch64__)
/* Android LP64 stat, independent of the build host's headers. */
struct rd_stat {
  unsigned long dev, ino;
  unsigned int mode, nlink, uid, gid;
  unsigned long rdev, pad;
  long size;
  int blksize, pad2;
  long blocks, atime, atime_ns, mtime, mtime_ns, ctime, ctime_ns, unused;
};
_Static_assert(sizeof(struct rd_stat) == 128, "arm64 stat");
int lstat(const char *, struct rd_stat *);
int stat(const char *, struct rd_stat *);
int fstat(int, struct rd_stat *);
int open(const char *, int, ...);
int access(const char *, int);
int fsync(int);
int ftruncate(int, long);
long pread(int, void *, unsigned long, long);
long pwrite(int, const void *, unsigned long, long);
long read(int, void *, unsigned long);
int unlink(const char *);
jint Java_test_Native_diskOpen(JNIEnv *e, jclass c) {
  (void)e; (void)c;
  const char *path = "/fixture.db";
  struct rd_stat st;
  if (lstat(path, &st)) return -*__errno();
  if ((st.mode & 0170000) != 0100000 || st.size != 1 || st.nlink != 1) return -101;
  if (access(path, 6) || !st.ino || st.blksize != 4096 || st.blocks != 1) return -102;
  if (open(path, 0x4000) != -1 || *__errno() != 20) return -103;
  int fd = open(path, 2 | 0x8000 | 0x80000);
  return fd < 0 ? -*__errno() : fd;
}
jint Java_test_Native_diskUpdate(JNIEnv *e, jclass c, jint fd) {
  (void)e; (void)c;
  struct rd_stat st, other;
  unsigned char value[3];
  if (fstat(fd, &st)) return -*__errno();
  if (stat("/fixture.db", &other) || st.ino != other.ino || st.dev != other.dev) return -104;
  if (pread(fd, value, 1, 0) != 1 || value[0] != 65) return -105;
  if (pwrite(fd, "BC", 2, 1) != 2 || read(fd, value, 3) != 3) return -106;
  if (value[0] != 65 || value[1] != 66 || value[2] != 67) return -107;
  if (ftruncate(fd, 2) || fsync(fd) || close(fd)) return -108;
  if (fstat(fd, &st) != -1 || *__errno() != 9) return -109;
  if (lstat("/fixture.db", &st) || st.size != 2) return -110;
  fd = open("/fixture.db-journal", 2 | 64 | 128, 0600);
  if (fd < 0 || write(fd, "x", 1) != 1 || close(fd)) return -111;
  if (unlink("/fixture.db-journal")) return -112;
  if (stat("/fixture.db-journal", &st) != -1 || *__errno() != 2) return -113;
  return 0;
}

void *mmap(void *, unsigned long, int, int, int, long);
int munmap(void *, unsigned long);
int msync(void *, unsigned long, int);
void *mremap(void *, unsigned long, unsigned long, int, ...);
#define MAP_FAILED ((void *)-1L)
static volatile unsigned char *shared;

jint Java_test_Native_mapStart(JNIEnv *e, jclass c) {
  (void)e; (void)c;
  int fd = open("/fixture.db-shm", 2 | 64 | 512, 0600);
  if (fd < 0 || ftruncate(fd, 32768) || pwrite(fd, "ab", 2, 0) != 2) return -201;
  shared = mmap(0, 32768, 3, 1, fd, 0);
  if (shared == MAP_FAILED) return -*__errno();
  if (((unsigned long)shared & 4095) || close(fd)) return -202;
  if (shared[0] != 'a' || shared[1] != 'b' || shared[32767]) return -203;
  shared[0] = 'G';
  shared[32767] = 'Z';
  return 0;
}

jint Java_test_Native_mapFinish(JNIEnv *e, jclass c) {
  (void)e; (void)c;
  if (shared[0] != 'J' || shared[1] != 'K' || shared[2]) return -204;
  int fd = open("/fixture.db-shm", 2);
  if (fd < 0 || ftruncate(fd, 32768) || shared[32767]) return -233;
  if (ftruncate(fd, 2) || close(fd)) return -234;
  if (munmap((void *)shared, 4096) != -1 || *__errno() != 22) return -205;
  shared[1] = 'M';
  shared[2] = '!';
  if (munmap((void *)shared, 32768)) return -206;
  if (munmap((void *)shared, 32768) != -1 || *__errno() != 22) return -207;
  return 0;
}

jint Java_test_Native_mapPeek(JNIEnv *e, jclass c) {
  (void)e; (void)c;
  return shared[0];
}

jint Java_test_Native_mapTruncated(JNIEnv *e, jclass c) {
  (void)e; (void)c;
  int fd = open("/fixture.db-shm", 2);
  if (fd < 0 || ftruncate(fd, 2) || close(fd)) return -208;
  return shared[32767];
}

jint Java_test_Native_mapOffset(JNIEnv *e, jclass c) {
  (void)e; (void)c;
  int fd = open("/pages", 2 | 64 | 512, 0600);
  if (fd < 0 || pwrite(fd, "Ax", 2, 4096) != 2) return -210;
  volatile unsigned char *p = mmap(0, 2, 3, 1, fd, 4096);
  if (p == MAP_FAILED) return -*__errno();
  if (p[0] != 'A' || p[1] != 'x' || p[2]) return -211;
  p[0] = 'B';
  unsigned char b[3];
  if (pread(fd, b, 2, 4096) != 2 || b[0] != 'B') return -212;
  if (pwrite(fd, "C", 1, 4097) != 1 || p[1] != 'C') return -213;
  if (mmap(0, 2, 3, 1, fd, 4096) != MAP_FAILED || *__errno() != 95) return -214;
  if (mremap((void *)p, 2, 8192, 1) != MAP_FAILED || *__errno() != 95) return -215;
  p[0] = 'D';
  p[2] = 'X';
  if (msync((void *)p, 2, 4) || read(fd, b, 1) != 1 || b[0]) return -216;
  if (pread(fd, b, 3, 4096) != 2 || b[0] != 'D' || b[1] != 'C') return -217;
  if (munmap((void *)p, 2) || close(fd)) return -218;
  fd = open("/pages", 0);
  if (mmap(0, 1, 3, 1, fd, 0) != MAP_FAILED || *__errno() != 13) return -219;
  volatile unsigned char *copy = mmap(0, 2, 3, 2, fd, 4096);
  if (copy == MAP_FAILED || copy[0] != 'D') return -220;
  copy[0] = 'Q';
  if (msync((void *)copy, 2, 4) || munmap((void *)copy, 2)) return -221;
  if (pread(fd, b, 2, 4096) != 2 || b[0] != 'D') return -222;
  if (mmap(0, 0, 1, 1, fd, 0) != MAP_FAILED || *__errno() != 22) return -223;
  if (mmap(0, 1, 1, 1, fd, 1) != MAP_FAILED || *__errno() != 22) return -224;
  if (mmap(0, 1, 1, 1, fd, 1L << 32) != MAP_FAILED || *__errno() != 22) return -225;
  if (mmap(0, 1, 5, 1, fd, 0) != MAP_FAILED || *__errno() != 13) return -226;
  if (mmap(0, 1, 1, 17, fd, 0) != MAP_FAILED || *__errno() != 95) return -227;
  if (mmap(0, ~0UL, 1, 1, fd, 0) != MAP_FAILED || *__errno() != 12) return -228;
  if (mmap(0, 1, 1, 0, fd, 0) != MAP_FAILED || *__errno() != 22) return -235;
  if (close(fd) || mmap(0, 1, 1, 1, fd, 0) != MAP_FAILED || *__errno() != 9) return -229;
  fd = open("/pages", 1);
  if (mmap(0, 1, 1, 2, fd, 0) != MAP_FAILED || *__errno() != 13) return -236;
  if (close(fd)) return -237;
  return 0;
}

jint Java_test_Native_mapReadOnly(JNIEnv *e, jclass c) {
  (void)e; (void)c;
  int fd = open("/ro", 2 | 64 | 512, 0600);
  if (fd < 0 || write(fd, "R", 1) != 1) return -230;
  volatile unsigned char *p = mmap(0, 1, 1, 1, fd, 0);
  if (p == MAP_FAILED || p[0] != 'R' || close(fd)) return -231;
  p[0] = 'W';
  return -232;
}
#endif
jint Java_test_Native_netOpen(JNIEnv *e,jclass c,jint port) {
  (void)e; (void)c;
  char service[16]; rd_addrinfo hints={0}, *r=0;
  hints.flags=12; hints.family=2; hints.socktype=1;
  snprintf(service,sizeof service,"%d",port);
  int status=getaddrinfo("127.0.0.1",service,&hints,&r);
  if(status!=0)return -1000-status;
  int fd=socket(r->family,r->socktype,r->protocol);
  if(fd>=0 && connect(fd,r->addr,r->addrlen)!=0){int error=*__errno();close(fd);fd=-error;}
  freeaddrinfo(r);
  return fd;
}
jint Java_test_Native_netExchange(JNIEnv *e,jclass c,jint fd) {
  (void)e; (void)c; unsigned char reply[4];
  if(write(fd,"ping",4)!=4)return -*__errno();
  if(recv(fd,reply,4,256)!=4)return -*__errno();
  return (jint)(((unsigned int)reply[0]<<24)|((unsigned int)reply[1]<<16)|((unsigned int)reply[2]<<8)|reply[3]);
}
jint Java_test_Native_netRead(JNIEnv *e,jclass c,jint fd) {(void)e;(void)c;char b;return (jint)recv(fd,&b,1,64);}
jint Java_test_Native_netShutdown(JNIEnv *e,jclass c,jint fd) {(void)e;(void)c;return shutdown(fd,1);}
jint Java_test_Native_netClose(JNIEnv *e,jclass c,jint fd) {(void)e;(void)c;return close(fd);}
jint Java_test_Native_netErrno(JNIEnv *e,jclass c) {(void)e;(void)c;return *__errno();}
jint Java_test_Native_missing(JNIEnv *e,jclass c) {(void)e;(void)c;return gethostbyname("localhost")!=0;}
/* M9 additions: string regions, ExceptionCheck (slot 228), float varargs, libm. */
float fmodf(float, float);
double floor(double);
jstring Java_test_Native_extras(JNIEnv *e,jclass c,jstring s,jfloat x) {(void)c;char sub[16];unsigned short u[2];char buf[128];
  JCALL(e,221,void(*)(JNIEnv*,jstring,jint,jint,char*))(e,s,1,3,sub);
  JCALL(e,220,void(*)(JNIEnv*,jstring,jint,jint,unsigned short*))(e,s,0,2,u);
  jint pending=JCALL(e,228,unsigned char(*)(JNIEnv*))(e);
  snprintf(buf,sizeof buf,"%s|%u,%u|%d|%.3f|%g|%.2e",sub,(unsigned)u[0],(unsigned)u[1],pending,(double)fmodf(x,2.0f),floor((double)x)+0.25,12345.678);
  return JCALL(e,167,jstring(*)(JNIEnv*,const char*))(e,buf);}
/* Call*MethodV through a real C variadic wrapper (what jni.h's C++ API does). */
typedef __builtin_va_list rd_va_list;
static jint call_int_v(JNIEnv *e,jclass c,void *m,...) {rd_va_list ap;__builtin_va_start(ap,m);jint r=JCALL(e,130,jint(*)(JNIEnv*,jclass,void*,rd_va_list))(e,c,m,ap);__builtin_va_end(ap);return r;}
static jlong call_long_v(JNIEnv *e,jclass c,void *m,...) {rd_va_list ap;__builtin_va_start(ap,m);jlong r=JCALL(e,133,jlong(*)(JNIEnv*,jclass,void*,rd_va_list))(e,c,m,ap);__builtin_va_end(ap);return r;}
jint Java_test_Native_callbackv(JNIEnv *e,jclass c,jint value) {void *m=JCALL(e,113,void*(*)(JNIEnv*,jclass,const char*,const char*))(e,c,"twice","(I)I");return call_int_v(e,c,m,value);}
jlong Java_test_Native_mixv(JNIEnv *e,jclass c) {void *m=JCALL(e,113,void*(*)(JNIEnv*,jclass,const char*,const char*))(e,c,"mix","(IJD)J");return call_long_v(e,c,m,(jint)3,(jlong)1000000000000LL,(jdouble)2.75);}
