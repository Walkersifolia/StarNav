// WinHTTP and Authenticode for StarNav's own release packages.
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
HRESULT WINAPI project_policy(PCRYPT_PROVIDER_DATA,DWORD error,DWORD,DWORD count,
        PWTD_GENERIC_CHAIN_POLICY_SIGNER_INFO* signers,void*){
    if(error)return HRESULT_FROM_WIN32(error);
    if(!count || !signers[0]->pChainContext)return TRUST_E_NOSIGNATURE;
    AUTHENTICODE_EXTRA_CERT_CHAIN_POLICY_PARA extra{};
    extra.cbSize=sizeof(extra);extra.pSignerInfo=signers[0]->pMsgSignerInfo;
    CERT_CHAIN_POLICY_PARA para{};para.cbSize=sizeof(para);para.pvExtraPolicyPara=&extra;
    CERT_CHAIN_POLICY_STATUS status{};status.cbSize=sizeof(status);
    if(!CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_AUTHENTICODE,
            signers[0]->pChainContext,&para,&status))return TRUST_E_SUBJECT_NOT_TRUSTED;
    return status.dwError;
}
bool publisher(const wchar_t* path,const char* fingerprint,const BYTE* projectCert,DWORD length){
    WINTRUST_FILE_INFO file{};file.cbStruct=sizeof(file);file.pcwszFilePath=path;
    WINTRUST_DATA ctx{};ctx.cbStruct=sizeof(ctx);ctx.dwUIChoice=WTD_UI_NONE;
    ctx.dwUnionChoice=WTD_CHOICE_FILE;ctx.pFile=&file;ctx.dwStateAction=WTD_STATEACTION_VERIFY;
    GUID policy=WINTRUST_ACTION_GENERIC_VERIFY_V2;
    HCERTSTORE roots=nullptr;
    WTD_GENERIC_CHAIN_POLICY_CREATE_INFO chain{};chain.cbStruct=sizeof(chain);
    WTD_GENERIC_CHAIN_POLICY_DATA local{};local.cbStruct=sizeof(local);
    CERT_CHAIN_PARA params{};params.cbSize=sizeof(params);
    char purpose[]="1.3.6.1.5.5.7.3.3"; // Code Signing EKU
    LPSTR usages[]={purpose};
    // The project certificate belongs only to this verification, never the OS store.
    if(length){
        roots=CertOpenStore(CERT_STORE_PROV_MEMORY,0,0,0,nullptr);
        if(!roots)return false;
        CERT_CHAIN_ENGINE_CONFIG config{};config.cbSize=sizeof(config);config.hExclusiveRoot=roots;
        if(!CertAddEncodedCertificateToStore(roots,X509_ASN_ENCODING,projectCert,length,CERT_STORE_ADD_NEW,nullptr)
            || !CertCreateCertificateChainEngine(&config,&chain.hChainEngine)){
            CertCloseStore(roots,0);return false;
        }
        params.RequestedUsage.Usage={1,usages};
        chain.pChainPara=&params;
        local.pSignerChainInfo=&chain;local.pfnPolicyCallback=project_policy;
        ctx.pPolicyCallbackData=&local;
        policy=GUID WINTRUST_ACTION_GENERIC_CHAIN_VERIFY;
    }
    bool valid=false;
    if(WinVerifyTrust(nullptr,&policy,&ctx)==ERROR_SUCCESS){
        auto provider=WTHelperProvDataFromStateData(ctx.hWVTStateData);
        auto signer=provider?WTHelperGetProvSignerFromChain(provider,0,FALSE,0):nullptr;
        auto entry=signer?WTHelperGetProvCertFromChain(signer,0):nullptr;
        if(entry && entry->pCert){
            auto cert=entry->pCert;BYTE sum[32];DWORD bytes=sizeof(sum);
            valid=CryptHashCertificate2(BCRYPT_SHA256_ALGORITHM,0,nullptr,cert->pbCertEncoded,
                  cert->cbCertEncoded,sum,&bytes) && hex_match(sum,fingerprint);
        }
    }
    ctx.dwStateAction=WTD_STATEACTION_CLOSE;WinVerifyTrust(nullptr,&policy,&ctx);
    if(chain.hChainEngine)CertFreeCertificateChainEngine(chain.hChainEngine);
    if(roots)CertCloseStore(roots,0);
    return valid;
}
}

using Sink=int (*)(void*,const BYTE*,size_t);
extern "C" int release_request(const wchar_t* host,const wchar_t* path,int head,ULONGLONG start,ULONGLONG length,void* context,Sink sink){
    Internet session{WinHttpOpen(L"StarNav",WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,nullptr,nullptr,0)};
    if(!session)return -1;
    Internet connection{WinHttpConnect(session,host,INTERNET_DEFAULT_HTTPS_PORT,0)};
    if(!connection)return -1;
    Internet request{WinHttpOpenRequest(connection,head?L"HEAD":L"GET",path,nullptr,nullptr,nullptr,WINHTTP_FLAG_SECURE)};
    if(!request)return -1;
    if(head){
        DWORD policy=WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        if(!WinHttpSetOption(request,WINHTTP_OPTION_REDIRECT_POLICY,&policy,sizeof(policy)))return -1;
    }
    std::wstring range;
    if(length)range=L"Range: bytes="+std::to_wstring(start)+L"-"+std::to_wstring(start+length-1)+L"\r\n";
    if(!WinHttpSendRequest(request,length?range.c_str():nullptr,DWORD(range.size()),nullptr,0,0,0)
        || !WinHttpReceiveResponse(request,nullptr))return -1;
    DWORD code=0,size=sizeof(code);
    if(!WinHttpQueryHeaders(request,WINHTTP_QUERY_STATUS_CODE|WINHTTP_QUERY_FLAG_NUMBER,nullptr,&code,&size,nullptr))return -1;
    if(head){
        if(code!=301 && code!=302 && code!=303 && code!=307 && code!=308)return int(code);
        DWORD bytes=0;
        WinHttpQueryHeaders(request,WINHTTP_QUERY_LOCATION,nullptr,nullptr,&bytes,nullptr);
        std::vector<wchar_t> location(bytes/sizeof(wchar_t));
        if(!WinHttpQueryHeaders(request,WINHTTP_QUERY_LOCATION,nullptr,location.data(),&bytes,nullptr))return -1;
        int chars=int(bytes/sizeof(wchar_t));
        int count=WideCharToMultiByte(CP_UTF8,0,location.data(),chars,nullptr,0,nullptr,nullptr);
        std::string url(count,'\0');
        WideCharToMultiByte(CP_UTF8,0,location.data(),chars,url.data(),count,nullptr,nullptr);
        return sink(context,reinterpret_cast<const BYTE*>(url.data()),url.size())?200:-2;
    }
    if(length && code==200)return -3;
    if(code!=(length?206u:200u))return int(code);
    std::vector<BYTE> data(64*1024);
    for(;;){
        DWORD n=0;if(!WinHttpReadData(request,data.data(),DWORD(data.size()),&n))return -1;
        if(!n)return 200;
        if(!sink(context,data.data(),n))return -2;
    }
}

extern "C" void wait_for_setup(DWORD pid){
    HANDLE process=OpenProcess(SYNCHRONIZE,FALSE,pid);
    if(process){WaitForSingleObject(process,INFINITE);CloseHandle(process);}
}

extern "C" int release_verify(const wchar_t* path,const char* sha,const char* signer,const BYTE* cert,DWORD length){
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
    valid=valid && BCryptFinishHash(hash,digest,sizeof(digest),0)==0 && hex_match(digest,sha) && publisher(path,signer,cert,length);
    if(hash)BCryptDestroyHash(hash);if(alg)BCryptCloseAlgorithmProvider(alg,0);
    CloseHandle(file);
    return valid;
}
