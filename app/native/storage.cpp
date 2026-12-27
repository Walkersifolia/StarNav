#define NOMINMAX
#include <windows.h>
#include <winsqlite/winsqlite3.h>
#include <string>

// Same on-disk fields as the original local bookmarks. No import or migration.
namespace {
thread_local std::string failure;
constexpr auto bookmarks="CREATE TABLE IF NOT EXISTS bookmarks (id TEXT PRIMARY KEY,body TEXT,basis INTEGER,lat7 INTEGER,lon7 INTEGER,"
    "lat REAL,lon REAL,alt REAL,name TEXT,icon INTEGER,note TEXT,category TEXT,build TEXT,origin TEXT,UNIQUE(body,basis,lat7,lon7))";
struct Query {
    sqlite3 *db=nullptr;
    sqlite3_stmt *stmt=nullptr;
    ~Query(){if(stmt)sqlite3_finalize(stmt);if(db)sqlite3_close(db);}
    const char* error(){failure=sqlite3_errmsg(db);return failure.c_str();}
};
}

// Keep the user's update choices alongside bookmarks, without an updater sidecar.
extern "C" const char* read_update_options(const char* path,const char** data){
    Query q;
    if(sqlite3_open_v2(path,&q.db,SQLITE_OPEN_READONLY,nullptr)!=SQLITE_OK)return q.error();
    if(sqlite3_prepare_v2(q.db,"SELECT name FROM sqlite_master WHERE name='update_options'",-1,&q.stmt,nullptr)!=SQLITE_OK)return q.error();
    int rc=sqlite3_step(q.stmt);
    if(rc==SQLITE_DONE)return nullptr;
    if(rc!=SQLITE_ROW)return q.error();
    sqlite3_finalize(q.stmt);
    if(sqlite3_prepare_v2(q.db,"SELECT value FROM update_options WHERE rowid=1",-1,&q.stmt,nullptr)!=SQLITE_OK)return q.error();
    rc=sqlite3_step(q.stmt);
    if(rc==SQLITE_DONE)return nullptr;
    if(rc!=SQLITE_ROW)return q.error();
    thread_local std::string value;
    value=reinterpret_cast<const char*>(sqlite3_column_text(q.stmt,0));
    *data=value.c_str();
    return nullptr;
}

extern "C" const char* write_update_options(const char* path,const char* data){
    Query q;
    if(sqlite3_open(path,&q.db)!=SQLITE_OK)return q.error();
    if(sqlite3_exec(q.db,bookmarks,nullptr,nullptr,nullptr)!=SQLITE_OK)return q.error();
    if(sqlite3_exec(q.db,"CREATE TABLE IF NOT EXISTS update_options (value TEXT)",nullptr,nullptr,nullptr)!=SQLITE_OK)return q.error();
    if(sqlite3_prepare_v2(q.db,"INSERT OR REPLACE INTO update_options(rowid,value) VALUES(1,?1)",-1,&q.stmt,nullptr)!=SQLITE_OK)return q.error();
    sqlite3_bind_text(q.stmt,1,data,-1,SQLITE_STATIC);
    return sqlite3_step(q.stmt)==SQLITE_DONE?nullptr:q.error();
}

using Row=void (*)(void*,const char*,const char*,int,double,double,int,double,const char*,const char*,const char*);
extern "C" const char* get_marks(const char* path,void* ctx,Row row){
    Query q;
    if(sqlite3_open_v2(path,&q.db,SQLITE_OPEN_READONLY,nullptr)!=SQLITE_OK)return q.error();
    const char* sql="SELECT id,name,icon,lat,lon,alt,category,note,body FROM bookmarks WHERE basis=1 ORDER BY rowid DESC";
    if(sqlite3_prepare_v2(q.db,sql,-1,&q.stmt,nullptr)!=SQLITE_OK)return q.error();
    auto str=[&](int n){auto s=sqlite3_column_text(q.stmt,n);return s?reinterpret_cast<const char*>(s):"";};
    int rc;
    while((rc=sqlite3_step(q.stmt))==SQLITE_ROW){
        const int known=sqlite3_column_type(q.stmt,5)!=SQLITE_NULL;
        row(ctx,str(0),str(1),sqlite3_column_int(q.stmt,2),sqlite3_column_double(q.stmt,3),
            sqlite3_column_double(q.stmt,4),known,sqlite3_column_double(q.stmt,5),str(6),str(7),str(8));
    }
    return rc==SQLITE_DONE?nullptr:q.error();
}

extern "C" const char* edit_mark(const char* path,const char* id,const char* name){
    Query q;
    if(sqlite3_open_v2(path,&q.db,SQLITE_OPEN_READWRITE,nullptr)!=SQLITE_OK)return q.error();
    const char* sql=name ? "UPDATE bookmarks SET name=?2 WHERE id=?1 AND basis=1"
                         : "DELETE FROM bookmarks WHERE id=?1 AND basis=1";
    if(sqlite3_prepare_v2(q.db,sql,-1,&q.stmt,nullptr)!=SQLITE_OK)return q.error();
    sqlite3_bind_text(q.stmt,1,id,-1,SQLITE_STATIC);
    if(name)sqlite3_bind_text(q.stmt,2,name,-1,SQLITE_STATIC);
    return sqlite3_step(q.stmt)==SQLITE_DONE?nullptr:q.error();
}

extern "C" const char* add_mark(const char* path,const char* name,int icon,int lat7,int lon7,double lat,double lon,
                                int known,double alt,const char* note,const char* category,const char* origin,const char* body,int* added){
    Query q;
    if(sqlite3_open(path,&q.db)!=SQLITE_OK)return q.error();
    if(sqlite3_exec(q.db,bookmarks,nullptr,nullptr,nullptr)!=SQLITE_OK)return q.error();
    const char* insert="INSERT OR IGNORE INTO bookmarks(id,body,basis,lat7,lon7,lat,lon,alt,name,icon,note,category,build,origin) "
                       "VALUES(lower(hex(randomblob(16))),?11,1,?1,?2,?3,?4,?5,?6,?7,?8,?9,CASE WHEN ?11='nyx1' THEN '13468618' END,?10)";
    if(sqlite3_prepare_v2(q.db,insert,-1,&q.stmt,nullptr)!=SQLITE_OK)return q.error();
    sqlite3_bind_int(q.stmt,1,lat7);sqlite3_bind_int(q.stmt,2,lon7);
    sqlite3_bind_double(q.stmt,3,lat);sqlite3_bind_double(q.stmt,4,lon);
    if(known)sqlite3_bind_double(q.stmt,5,alt);else sqlite3_bind_null(q.stmt,5);
    sqlite3_bind_text(q.stmt,6,name,-1,SQLITE_STATIC);sqlite3_bind_int(q.stmt,7,icon);
    sqlite3_bind_text(q.stmt,8,note,-1,SQLITE_STATIC);sqlite3_bind_text(q.stmt,9,category,-1,SQLITE_STATIC);
    sqlite3_bind_text(q.stmt,10,origin,-1,SQLITE_STATIC);
    sqlite3_bind_text(q.stmt,11,body,-1,SQLITE_STATIC);
    if(sqlite3_step(q.stmt)!=SQLITE_DONE)return q.error();
    *added=sqlite3_changes(q.db);
    return nullptr;
}
