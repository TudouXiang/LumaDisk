import {color} from "./common.js"
export const tau = Math.PI*2
export const start = -Math.PI/2

export function sectors(parent) {
  const list=parent.children||[]
  let leftover=parent.value
  const result=[]
  for(const child of list){
    if(child.value>0){leftover-=child.value;result.push(child)}
  }
  if(leftover>0 && parent.dir && parent.count>list.length) {
    result.push({id:parent.id,name:"其他 "+(parent.count-list.length)+" 项",dir:false,rest:true,value:leftover})
  }
  return result
}

// Angular intervals stay in the same coordinate system for every ring.
// Leaf files end in their own ring so the gaps convey the real tree depth.
export function radial(root,depth=3){
  const out=[]
  const walk=(node,level,from,width,branch,tone)=>{
    if(!node.value || level>=depth || !node.children?.length) return
    let at=from
    sectors(node).forEach((part,index)=>{
      const sweep=width*part.value/node.value
      const shade=part.rest?"#81899d":tone||color(index)
      const key=branch ?? part.id
      out.push({part,level,at,sweep,shade,key,index})
      if(sweep>.011 && part.dir) walk(part,level+1,at,sweep,key,shade)
      at+=sweep
    })
  }
  walk(root,0,start,tau,null,null)
  return out
}

// Balanced bisection keeps the area proportional and the tile aspect ratios
// usable even when the largest file dwarfs the rest of the directory.
export function tiles(root,width,height) {
  const result=[]
  const split=(items,amount,x,y,w,h)=>{
    if(!items.length || !amount) return
    if(items.length===1) {result.push({...items[0],x,y,w,h});return}
    let sum=items[0].part.value, i=1
    while(i<items.length-1&&Math.abs(sum+items[i].part.value-amount/2)<Math.abs(sum-amount/2)){
      sum+=items[i++].part.value
    }
    const ratio=sum/amount
    const head=items.slice(0,i),tail=items.slice(i)
    if(w>=h){
      split(head,sum,x,y,w*ratio,h)
      split(tail,amount-sum,x+w*ratio,y,w*(1-ratio),h)
    }else{
      split(head,sum,x,y,w,h*ratio)
      split(tail,amount-sum,x,y+h*ratio,w,h*(1-ratio))
    }
  }
  const list=sectors(root).map((part,i)=>({part,key:part.id,shade:part.rest?"#969faf":color(i)}))
  list.sort((a,b)=>b.part.value-a.part.value)
  split(list,root.value,0,0,width,height)
  return result
}
