// Worker for the PanelReader byte stream. No widget, console window or screen access.
#define NOMINMAX
#include <windows.h>
#include "onnxruntime_c_api.h"
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <fstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
constexpr int H=48,maxWidth=3200;
const OrtApi* ort;
void ok(OrtStatus* status){
    if(status){std::string e=ort->GetErrorMessage(status);ort->ReleaseStatus(status);throw std::runtime_error(e);}
}
void reply(const std::string& text){
    auto bytes=text+"\n";DWORD n;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE),bytes.data(),static_cast<DWORD>(bytes.size()),&n,nullptr);
}
bool readBytes(void* buffer,DWORD count){
    auto p=static_cast<unsigned char*>(buffer);
    while(count){
        DWORD n=0;
        if(!ReadFile(GetStdHandle(STD_INPUT_HANDLE),p,count,&n,nullptr)||!n)return false;
        p+=n;count-=n;
    }
    return true;
}
// Half-pixel linear resize, OpenCV's 8-bit fixed-point weights. Keep B,G,R order.
struct SampleAxis {
    int a,b,wa,wb;
    SampleAxis(int i,int src,int dst){
        float p=float((i+0.5)*src/dst-0.5);int j=int(std::floor(p));
        a=std::clamp(j,0,src-1);b=std::clamp(j+1,0,src-1);
        wb=int(std::nearbyint((p-j)*2048));wa=2048-wb;
    }
};
void prepare(const unsigned char* row,int sourceWidth,int sourceHeight,float* planes,int W){
    for(int y=0;y<H;y++){
        SampleAxis sy(y,sourceHeight,H);
        for(int x=0;x<W;x++){
            SampleAxis sx(x,sourceWidth,W);
            for(int ch=0;ch<3;ch++){
                auto horizontal=[&](int iy){auto p=row+iy*sourceWidth*4+ch;return p[4*sx.a]*sx.wa+p[4*sx.b]*sx.wb;};
                int top=(sy.wa*(horizontal(sy.a)>>4))>>16;
                int bottom=(sy.wb*(horizontal(sy.b)>>4))>>16;
                int pixel=(top+bottom+2)>>2;
                planes[(ch*H+y)*W+x]=(pixel-127.5f)*(1.f/127.5f);
            }
        }
    }
}
class Medium {
    OrtEnv* env=nullptr;
    OrtSession* session=nullptr;
    OrtMemoryInfo* mem=nullptr;
    OrtValue* input=nullptr;
    std::string output;
    int W=0;
    std::vector<float> pixels;
    std::vector<std::string> alphabet;
public:
    explicit Medium(const std::wstring& folder){
        // The bundled PP-OCRv6 config contains one UTF-8 symbol per YAML list item.
        std::ifstream dictionary((folder+L"\\inference.yml").c_str(),std::ios::binary);
        std::string line;bool symbols=false;alphabet.emplace_back();
        while(std::getline(dictionary,line)){
            if(!line.empty() && line.back()=='\r')line.pop_back();
            if(line=="  character_dict:"){symbols=true;continue;}
            if(!symbols || line.rfind("  - ",0)!=0)continue;
            std::string value=line.substr(4);
            if(value=="''''")value="'";
            else if(value.size()>=2 && value.front()=='\'' && value.back()=='\'')value=value.substr(1,value.size()-2);
            alphabet.push_back(value);
        }
        alphabet.emplace_back(" ");
        ok(ort->CreateEnv(ORT_LOGGING_LEVEL_WARNING,"nyx",&env));
        OrtSessionOptions* options=nullptr;ok(ort->CreateSessionOptions(&options));
        ok(ort->SetIntraOpNumThreads(options,2));ok(ort->SetInterOpNumThreads(options,1));
        ok(ort->AddSessionConfigEntry(options,"session.intra_op.allow_spinning","0"));
        ok(ort->SetSessionGraphOptimizationLevel(options,ORT_ENABLE_ALL));
        auto status=ort->CreateSession(env,(folder+L"\\inference.onnx").c_str(),options,&session);
        ort->ReleaseSessionOptions(options);ok(status);
        OrtAllocator* allocator=nullptr;ok(ort->GetAllocatorWithDefaultOptions(&allocator));
        char* key=nullptr;ok(ort->SessionGetOutputName(session,0,allocator,&key));output=key;allocator->Free(allocator,key);
        ok(ort->CreateCpuMemoryInfo(OrtArenaAllocator,OrtMemTypeDefault,&mem));
    }
    ~Medium(){if(input)ort->ReleaseValue(input);ort->ReleaseMemoryInfo(mem);ort->ReleaseSession(session);ort->ReleaseEnv(env);}
    std::string read(const unsigned char* bytes,int sourceWidth,int sourceHeight){
        // Scale the entire row to the cap, never truncate its left or right edge.
        int width=std::min(2*sourceWidth,maxWidth);
        if(W!=width){
            if(input)ort->ReleaseValue(input);
            input=nullptr;
            W=width;
            pixels.resize(3*W*H);
            const int64_t shape[]={1,3,H,W};
            ok(ort->CreateTensorWithDataAsOrtValue(mem,pixels.data(),pixels.size()*sizeof(float),shape,4,ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT,&input));
        }
        prepare(bytes,sourceWidth,sourceHeight,pixels.data(),W);
        const char *name="x",*outname=output.c_str();const OrtValue* inputs[]={input};OrtValue* out=nullptr;
        ok(ort->Run(session,nullptr,&name,inputs,1,&outname,1,&out));
        OrtTensorTypeAndShapeInfo* info=nullptr;ok(ort->GetTensorTypeAndShape(out,&info));
        int64_t dims[3];ok(ort->GetDimensions(info,dims,3));ort->ReleaseTensorTypeAndShapeInfo(info);
        if(size_t(dims[2])!=alphabet.size())throw std::runtime_error("alphabet mismatch");
        void* raw=nullptr;ok(ort->GetTensorMutableData(out,&raw));
        std::string text;int last=-1;
        for(int64_t i=0;i<dims[1];i++){
            const float* row=static_cast<const float*>(raw)+i*dims[2];
            int k=int(std::max_element(row,row+dims[2])-row);
            if(k && k!=last)text+=alphabet[k];last=k;
        }
        ort->ReleaseValue(out);return text;
    }
};
}
extern "C" int ocr_rows(const wchar_t* path){
    std::wstring folder(path);
    auto dll=LoadLibraryExW((folder+L"\\onnxruntime.dll").c_str(),nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
    if(!dll){reply("MODEL_ERROR ONNX Runtime "+std::to_string(GetLastError()));return 1;}
    auto get=reinterpret_cast<decltype(&OrtGetApiBase)>(GetProcAddress(dll,"OrtGetApiBase"));
    if(!get || !(ort=get()->GetApi(ORT_API_VERSION))){reply("MODEL_ERROR ONNX Runtime API");return 1;}
    try {
        Medium engine(folder);reply(std::string("MODEL ")+get()->GetVersionString()+" CPUExecutionProvider");
        std::vector<unsigned char> frame;
        for(;;){
            int32_t header[3]; // LE width, height, hasZone. SolarSystem, Root, optional Zone.
            if(!readBytes(header,sizeof header))return 0;
            const int width=header[0],height=header[1],rows=header[2]?3:2;
            const size_t rowBytes=size_t(width)*height*4;
            frame.resize(rows*rowBytes);
            if(!readBytes(frame.data(),DWORD(frame.size())))return 0;
            for(int i=0;i<rows;i++)reply(engine.read(frame.data()+i*rowBytes,width,height));
        }
    }catch(const std::exception& e){reply(std::string("MODEL_ERROR ")+e.what());return 1;}
}
