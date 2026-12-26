package auth

import "net/http"

func RegisterOAuthRoutes(mux *http.ServeMux) {
    mux.HandleFunc("GET /api/auth/oauth/{provider}", func(w http.ResponseWriter, r *http.Request) {
        w.WriteHeader(http.StatusOK)
    })
    mux.HandleFunc("GET /api/auth/health", func(w http.ResponseWriter, r *http.Request) {
        w.WriteHeader(http.StatusOK)
    })
}
