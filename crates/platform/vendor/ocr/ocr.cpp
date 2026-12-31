// Local OCR worker. The caller supplies a single greyscale image and the
// bundled language files. No caller filenames, network, temporary image or text.
#include <tesseract/baseapi.h>
#include <tesseract/resultiterator.h>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <io.h>
#include <memory>
#include <vector>
#include <string>
#include <cstdint>
#include <algorithm>
static std::vector<char> ukr, eng;
static bool model(const char* path, std::vector<char>* data) {
    std::string name(path);
    name.erase(0,name.find_last_of("/\\")+1);
    if(name=="ukr.traineddata") *data=ukr;
    else if(name=="eng.traineddata") *data=eng;
    else return false;
    return !data->empty();
}
static bool read_blob(std::vector<char>& dst, std::size_t n) {
    dst.resize(n);
    return !n || std::fread(dst.data(),1,n,stdin)==n;
}
int main() {
    _setmode(_fileno(stdin),_O_BINARY);
    _setmode(_fileno(stdout),_O_BINARY);
    unsigned header[6];
    if(std::fread(header,4,6,stdin)!=6 || header[0]!=0x3152434F) return 2;
    const unsigned w=header[1],h=header[2],mode=header[5];
    if(w<12||h<12||w>16384||h>16384||w*h>32000000||header[3]!=3825102||
       (header[4]&&header[4]!=4113088)) return 3;
    std::vector<char> gray;
    if(!read_blob(ukr,header[3])||!read_blob(eng,header[4])||!read_blob(gray,w*h)) return 4;
    tesseract::TessBaseAPI api;
    const char* lang=eng.empty()?"ukr":"ukr+eng";
    if(api.Init(".",0,lang,tesseract::OEM_LSTM_ONLY,nullptr,0,nullptr,nullptr,false,model)!=0) return 5;
    ukr.clear(); ukr.shrink_to_fit(); eng.clear(); eng.shrink_to_fit();
    api.SetPageSegMode(mode==6?tesseract::PSM_SINGLE_BLOCK:mode==3?tesseract::PSM_AUTO:tesseract::PSM_SPARSE_TEXT);
    api.SetImage(reinterpret_cast<const unsigned char*>(gray.data()),w,h,1,w);
    api.SetSourceResolution(240);
    if(api.Recognize(nullptr)!=0) return 6;
    std::unique_ptr<tesseract::ResultIterator> lines(api.GetIterator());
    if(!lines) return 0;
    int line=0,total=0;
    do {
        if(lines->IsAtBeginningOf(tesseract::RIL_TEXTLINE)) ++line;
        int l=0,t=0,r=0,b=0;
        auto level=tesseract::RIL_WORD;
        if(!lines->BoundingBox(level,&l,&t,&r,&b)) continue;
        std::unique_ptr<char[]> word(lines->GetUTF8Text(level));
        if(!word)continue;
        std::string text(word.get());
        if(text.empty()||text.size()>1000)continue;
        for(char& c:text) if(static_cast<unsigned char>(c)<32)c=' ';
        std::printf("%d\t%d\t%d\t%d\t%d\t%d\t%s\n",line,l,t,r,b,int(lines->Confidence(level)),text.c_str());
    }while(++total<24000 && lines->Next(tesseract::RIL_WORD));
    return 0;
}
