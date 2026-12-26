from fastapi import FastAPI

app = FastAPI()

@app.post("/api/auth/mfa/enroll")
async def enroll_mfa():
    return {"secret": "totp-secret-placeholder"}

@app.post("/api/auth/mfa/verify")
async def verify_mfa():
    return {"verified": True}
