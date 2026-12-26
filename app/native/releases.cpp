// Native equivalents of the Windows download, file digest and publisher checks in releases.py.
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <winhttp.h>
#include <wincrypt.h>
#include <wintrust.h>
#include <softpub.h>
#include <bcrypt.h>
#include <string>
#include <vector>

namespace {
struct Internet {
    HINTERNET value;
    ~Internet(){if(value)WinHttpCloseHandle(value);}
    operator HINTERNET()const{return value;}
};
bool hex_match(const BYTE* digest,const char* expected){
    const char* digits="0123456789abcdef";
    for(int i=0;i<32;++i){
        if(expected[2*i]!=digits[digest[i]>>4] || expected[2*i+1]!=digits[digest[i]&15])return false;
    }
    return true;
}
bool publisher(const wchar_t* path,const char* fingerprint){
    WINTRUST_FILE_INFO file{};file.cbStruct=sizeof(file);file.pcwszFilePath=path;
    WINTRUST_DATA ctx{};ctx.cbStruct=sizeof(ctx);ctx.dwUIChoice=WTD_UI_NONE;
    ctx.dwUnionChoice=WTD_CHOICE_FILE;ctx.pFile=&file;ctx.dwStateAction=WTD_STATEACTION_VERIFY;
    GUID policy=WINTRUST_ACTION_GENERIC_VERIFY_V2;
    bool valid=false;
    if(WinVerifyTrust(nullptr,&policy,&ctx)==ERROR_SUCCESS){
        auto provider=WTHelperProvDataFromStateData(ctx.hWVTStateData);
        auto signer=provider?WTHelperGetProvSignerFromChain(provider,0,FALSE,0):nullptr;
        auto entry=signer?WTHelperGetProvCertFromChain(signer,0):nullptr;
        if(entry && entry->pCert){
            auto cert=entry->pCert;BYTE sum[32];DWORD length=sizeof(sum);
            valid=CryptHashCertificate2(BCRYPT_SHA256_ALGORITHM,0,nullptr,cert->pbCertEncoded,
                  cert->cbCertEncoded,sum,&length) && hex_match(sum,fingerprint);
        }
    }
    ctx.dwStateAction=WTD_STATEACTION_CLOSE;WinVerifyTrust(nullptr,&policy,&ctx);
    return valid;
}
}

using Sink=int (*)(void*,const BYTE*,size_t);
extern "C" int release_get(const wchar_t* host,const wchar_t* path,void* context,Sink sink){
    Internet session{WinHttpOpen(L"StarNav",WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,nullptr,nullptr,0)};
    if(!session)return -1;
    Internet connection{WinHttpConnect(session,host,INTERNET_DEFAULT_HTTPS_PORT,0)};
    if(!connection)return -1;
    Internet request{WinHttpOpenRequest(connection,L"GET",path,nullptr,nullptr,nullptr,WINHTTP_FLAG_SECURE)};
    if(!request || !WinHttpSendRequest(request,nullptr,0,nullptr,0,0,0) || !WinHttpReceiveResponse(request,nullptr))return -1;
    DWORD code=0,size=sizeof(code);
    if(!WinHttpQueryHeaders(request,WINHTTP_QUERY_STATUS_CODE|WINHTTP_QUERY_FLAG_NUMBER,nullptr,&code,&size,nullptr))return -1;
    if(code!=200)return int(code);
    std::vector<BYTE> data(64*1024);
    for(;;){
        DWORD n=0;if(!WinHttpReadData(request,data.data(),DWORD(data.size()),&n))return -1;
        if(!n)return 200;
        if(!sink(context,data.data(),n))return -2;
    }
}

extern "C" int release_verify(const wchar_t* path,const char* sha,const char* signer){
    HANDLE file=CreateFileW(path,GENERIC_READ,FILE_SHARE_READ,nullptr,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL,nullptr);
    if(file==INVALID_HANDLE_VALUE)return 0;
    BCRYPT_ALG_HANDLE alg=nullptr;BCRYPT_HASH_HANDLE hash=nullptr;
    bool valid=BCryptOpenAlgorithmProvider(&alg,BCRYPT_SHA256_ALGORITHM,nullptr,0)==0 &&
               BCryptCreateHash(alg,&hash,nullptr,0,nullptr,0,0)==0;
    std::vector<BYTE> data(64*1024);
    while(valid){
        DWORD n=0;valid=ReadFile(file,data.data(),DWORD(data.size()),&n,nullptr)!=0;
        if(!valid || !n)break;
        valid=BCryptHashData(hash,data.data(),n,0)==0;
    }
    BYTE digest[32];
    valid=valid && BCryptFinishHash(hash,digest,sizeof(digest),0)==0 && hex_match(digest,sha) && publisher(path,signer);
    if(hash)BCryptDestroyHash(hash);if(alg)BCryptCloseAlgorithmProvider(alg,0);
    CloseHandle(file);
    return valid;
}
