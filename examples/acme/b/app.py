from prices import total


def invoice(prices):
    return {"total": total(prices)}
